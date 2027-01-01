//! The change log: every patch the document applied, numbered, so that
//! anything outside it can catch up from the version it last saw
//! (ADR 18).

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::change::Patch;

/// Which document a [`Version`] belongs to: unique per `Document`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct DocId(u64);

impl DocId {
    /// A new id, never handed out before in this process.
    pub(crate) fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        DocId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A version of a document's text.
///
/// The document it belongs to, and how many patches that document had
/// applied. Every `run` that changes the text, every `undo` and every
/// `redo` makes a new one, so undo moves the version on, not back: each
/// version names one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version {
    doc: DocId,
    count: u64,
}

/// The default size limit of the change log: 4 MiB of patches.
pub const DEFAULT_LOG_LIMIT: usize = 4 << 20;

/// The patches applied, oldest first, each with the text it deleted,
/// bounded by
/// bytes. `entries[i]` leads from version `first + i` to `first + i +
/// 1`, so a version is found by subtraction.
#[derive(Clone)]
pub(crate) struct ChangeLog {
    doc: DocId,
    entries: VecDeque<Entry>,
    /// The oldest version still caught up from.
    first: u64,
    /// The sum of the entries' sizes, deleted text included.
    size: usize,
    /// Above this many bytes, the oldest patches are dropped.
    limit: usize,
}

/// A patch applied, and the text it deleted, which the patch alone
/// doesn't keep (`Delete(n)`): a change in lines and columns needs it
/// (where the replaced text ended), long after the old text is gone.
///
/// The deleted text, not the whole inverse: it is the inverse's text
/// (the patch's `Delete(n)`s say how much of it each edit took), and
/// costs nothing where nothing was deleted, as when typing. Keeping the
/// inverse cost 50 ns a change on one cursor, cloned or shared through
/// `Arc` alike (docs/benchmarks.md).
#[derive(Clone)]
struct Entry {
    patch: Patch,
    deleted: String,
}

impl Entry {
    fn size(&self) -> usize {
        self.patch.size() + self.deleted.len()
    }
}

impl ChangeLog {
    /// An empty log for a new document.
    pub(crate) fn new() -> Self {
        Self { doc: DocId::fresh(), entries: VecDeque::new(), first: 0, size: 0, limit: DEFAULT_LOG_LIMIT }
    }

    /// The current version: after the last patch logged.
    pub(crate) fn version(&self) -> Version {
        Version { doc: self.doc, count: self.first + self.entries.len() as u64 }
    }

    /// Log a patch just applied, with the text it deleted, then drop the
    /// oldest entries past the limit. The newest is always kept, so a
    /// consumer one behind can catch up after any change.
    pub(crate) fn push(&mut self, patch: Patch, deleted: String) {
        let entry = Entry { patch, deleted };
        self.size += entry.size();
        self.entries.push_back(entry);
        self.trim();
    }

    /// The bytes the entries take, deleted text included.
    #[cfg(test)]
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// Is `version` one of this document's?
    pub(crate) fn owns(&self, version: Version) -> bool {
        version.doc == self.doc
    }

    /// The newest patch logged, if any.
    pub(crate) fn last(&self) -> Option<&Patch> {
        self.entries.back().map(|entry| &entry.patch)
    }

    /// Set the most bytes the log may keep; past it, the oldest patches
    /// are dropped now.
    pub(crate) fn set_limit(&mut self, bytes: usize) {
        self.limit = bytes;
        self.trim();
    }

    fn trim(&mut self) {
        while self.size > self.limit && self.entries.len() > 1 {
            let oldest = self.entries.pop_front().expect("more than one entry");
            self.size -= oldest.size();
            self.first += 1;
        }
    }

    /// The patches applied since `version`, oldest first.
    pub(crate) fn since(&self, version: Version) -> Result<impl ExactSizeIterator<Item = &Patch>, LogError> {
        Ok(self.entries_since(version)?.map(|(patch, _)| patch))
    }

    /// The patches applied since `version` with the text each deleted,
    /// oldest first.
    pub(crate) fn entries_since(
        &self,
        version: Version,
    ) -> Result<impl ExactSizeIterator<Item = (&Patch, &str)>, LogError> {
        if version.doc != self.doc {
            return Err(LogError::OtherDocument);
        }
        if version.count < self.first {
            return Err(LogError::TooOld);
        }
        let start = (version.count - self.first) as usize;
        debug_assert!(start <= self.entries.len(), "a version from this document's future");
        let entries = self.entries.range(start.min(self.entries.len())..);
        Ok(entries.map(|entry| (&entry.patch, entry.deleted.as_str())))
    }
}

impl Default for ChangeLog {
    fn default() -> Self {
        Self::new()
    }
}

/// A summary, not the patches.
impl fmt::Debug for ChangeLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangeLog")
            .field("first", &self.first)
            .field("entries", &self.entries.len())
            .field("size", &self.size)
            .field("limit", &self.limit)
            .finish()
    }
}

/// Why the changes since a version can't be given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LogError {
    /// Older than the oldest patch the log still keeps: resync.
    TooOld,
    /// A version of another document.
    OtherDocument,
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LogError::TooOld => "the version is older than the change log keeps",
            LogError::OtherDocument => "the version belongs to another document",
        })
    }
}

impl std::error::Error for LogError {}
