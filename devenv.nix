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
  ];

  enterShell = ''
    echo "texere dev shell: $(rustc --version)"
  '';

  enterTest = ''
    cargo test --all-targets
  '';
}
