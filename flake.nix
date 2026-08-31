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
          pkgs.libffi
          pkgs.libxml2
          pkgs.stdenv.cc.cc.lib
          pkgs.zlib
        ];

        LLVM_SYS_221_PREFIX = "${llvm.llvm.dev}";
        LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [
          pkgs.libffi
          pkgs.libxml2
          pkgs.llvmPackages_22.llvm.lib
          pkgs.stdenv.cc.cc.lib
          pkgs.zlib
        ];
      };
    });
}
