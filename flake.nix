{
  description = "Dev shell with LLVM 23 for llvm-sys";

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
      llvm = pkgs.llvmPackages_23;
    in {
      devShells.default = pkgs.mkShell {
        buildInputs = [
          llvm.llvm
          llvm.llvm.dev
          pkgs.boehmgc
          pkgs.libffi
          pkgs.libxml2
          pkgs.stdenv.cc.cc.lib
          pkgs.zlib
        ];

        LLVM_SYS_231_PREFIX = "${llvm.llvm.dev}";
        LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [
          pkgs.boehmgc
          pkgs.libffi
          pkgs.libxml2
          llvm.llvm.lib
          pkgs.stdenv.cc.cc.lib
          pkgs.zlib
        ];
      };
    });
}
