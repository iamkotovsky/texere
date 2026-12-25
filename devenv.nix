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
    # Profiling the benchmarks (see PLAN.md, "Profiling"): valgrind's
    # callgrind counts instructions and simulates caches; perf reads the
    # CPU's own counters (cache and TLB misses, real cycles).
    valgrind
    perf
  ];

  enterShell = ''
    echo "texere dev shell: $(rustc --version)"
  '';

  enterTest = ''
    cargo test --all-targets
  '';
}
