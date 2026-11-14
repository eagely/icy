CARGO ?= cargo
CARGO_FLAGS ?=
NIX ?= nix
INSTALL_DIR ?= $(HOME)/.local/bin

LLVM_AVAILABLE := $(shell \
	if [ -n "$$LLVM_SYS_221_PREFIX" ] && [ -x "$$LLVM_SYS_221_PREFIX/bin/llvm-config" ]; then \
		echo yes; \
	elif command -v llvm-config-22 >/dev/null 2>&1; then \
		echo yes; \
	elif command -v llvm-config >/dev/null 2>&1 && \
		llvm-config --version 2>/dev/null | grep -q '^22\.'; then \
		echo yes; \
	fi)
NIX_AVAILABLE := $(shell command -v $(NIX) >/dev/null 2>&1 && echo yes)

ifndef LLVM_AVAILABLE
  ifndef NIX_AVAILABLE
    $(error LLVM 22 not found; install it and set LLVM_SYS_221_PREFIX)
  endif
  LLVM_RUN := $(NIX) develop --command
endif

.DEFAULT_GOAL := build-release

.PHONY: build-debug build-release install-debug install-release

build-debug:
	$(LLVM_RUN) $(CARGO) build $(CARGO_FLAGS)

build-release:
	$(LLVM_RUN) $(CARGO) build --release $(CARGO_FLAGS)

install-debug: build-debug
	@mkdir -p $(INSTALL_DIR)
	cp target/debug/icy $(INSTALL_DIR)/icy
	cp target/debug/libruntime.a $(INSTALL_DIR)/libruntime.a

install-release: build-release
	@mkdir -p $(INSTALL_DIR)
	cp target/release/icy $(INSTALL_DIR)/icy
	cp target/release/libruntime.a $(INSTALL_DIR)/libruntime.a
