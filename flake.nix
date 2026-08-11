{
  description = "Dev shell with LLVM 22 for llvm-sys";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = {
    self,
    nixpkgs,
    flake-utils,
  }:
    flake-utils.lib.eachDefaultSystem (system: let
      pkgs = import nixpkgs {inherit system;};
      llvm = pkgs.llvmPackages_22;
    in {
      devShells.default = pkgs.mkShell {
        buildInputs = [
          llvm.llvm
          llvm.llvm.dev
        ];

        LLVM_SYS_221_PREFIX = "${llvm.llvm.dev}";
      };
    });
}
