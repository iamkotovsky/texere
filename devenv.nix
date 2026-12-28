{ pkgs, ... }:

{
  # https://devenv.sh/languages/rust/
  languages.rust = {
    enable = true;
    channel = "stable";
    components = [ "rustc" "cargo" "clippy" "rustfmt" "rust-analyzer" "rust-src" ];
  };

  packages = with pkgs; [
    git
    cargo-watch
    # Profiling the benchmarks (see docs/benchmarks.md, "Profiling"): valgrind's
    # callgrind counts instructions and simulates caches; perf reads the
    # CPU's own counters (cache and TLB misses, real cycles).
    valgrind
    perf
    # A language server for markdown: links between the docs (go to
    # definition, broken-link warnings) in the editor.
    marksman
  ];

  enterShell = ''
    echo "texere dev shell: $(rustc --version)"
  '';

  enterTest = ''
    cargo test --all-targets
  '';
}
