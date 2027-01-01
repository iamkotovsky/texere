# texere

The core of a text editor, as a Rust library: text storage, edits,
multi-cursor selections, undo history and commands. What the keys mean,
how text is drawn and where files come from stay the editor's choice.

The name is Latin for "to weave", the root of the word *text*: a
document here is woven together from pieces of text.

> **Status:** early. The API is still changing and the crate is not on
> crates.io yet. See the [plan](PLAN.md) for what is done and what comes
> next.

## What's in it

- **Text:** a piece tree over UTF-8. Byte offsets, and lines found in
  O(log n). A position is never inside a char.
- **Changes:** a `Patch` is one step from a version of the text to the
  next. It can be applied, inverted, composed, and used to map
  positions. The other layers all work in patches.
- **Selections:** one or more regions, each with an anchor, a head and
  a goal column for vertical moves. They are kept sorted and merged.
- **History:** undo and redo restore both the text and the cursors.
  Typing can join one step, and old steps are dropped past a byte
  limit.
- **Commands:** motions, edits and modifiers built from small parts,
  like iterator adapters: `go(Right).until(' ').extend()`. Each command
  runs on every region, and the compiler builds one loop for it. A
  command built at runtime can be boxed instead.
- **Document:** the text, its history and a change log, in one type.
  Each `Selection` (a view's, a plugin's) catches up with changes made
  through any other.

## Example

```rust
use texere::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = Document::from("one\ntwo\nthree");

    // A cursor at the start of each line, typing on all three at once.
    let regions = Regions::from_regions(Region::cursor(0), [Region::cursor(4), Region::cursor(8)]);
    let mut view = doc.selection(regions)?;
    doc.run(&mut view, insert("- "))?;
    assert_eq!(doc.text().to_string(), "- one\n- two\n- three");

    // Select to the end of each line and delete: still one region each.
    doc.run(&mut view, go(LineEnd).extend())?;
    doc.run(&mut view, delete())?;
    assert_eq!(doc.text().to_string(), "- \n- \n- ");

    // Undo brings back the text and the selections from before the delete.
    doc.undo(&mut view)?;
    assert_eq!(doc.text().to_string(), "- one\n- two\n- three");
    assert_eq!(doc.current(&mut view)?.len(), 3);
    Ok(())
}
```

## Documentation

- [Architecture](docs/architecture.md): the layers, the files, and how a
  change flows through them.
- [Design](docs/design/): one file for each layer.
- [Decision records](docs/adr/): why things are the way they are, and
  what was rejected.
- [Benchmarks](docs/benchmarks.md) and [testing](docs/testing.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms
or conditions.
