CARGO ?= cargo
CARGO_FLAGS ?=
NIX ?= nix
INSTALL_DIR ?= $(HOME)/.local/bin

LLVM_AVAILABLE := $(shell \
	if [ -n "$$LLVM_SYS_231_PREFIX" ] && [ -x "$$LLVM_SYS_231_PREFIX/bin/llvm-config" ]; then \
		echo yes; \
	elif command -v llvm-config-23 >/dev/null 2>&1; then \
		echo yes; \
	elif command -v llvm-config >/dev/null 2>&1 && \
		llvm-config --version 2>/dev/null | grep -q '^23\.'; then \
		echo yes; \
	fi)
NIX_AVAILABLE := $(shell command -v $(NIX) >/dev/null 2>&1 && echo yes)

ifndef LLVM_AVAILABLE
  ifndef NIX_AVAILABLE
    $(error LLVM 23 not found; install it and set LLVM_SYS_231_PREFIX)
  endif
  LLVM_RUN := $(NIX) develop --command
endif

.DEFAULT_GOAL := build

.PHONY: build-debug build install-debug install test

build-debug:
	$(LLVM_RUN) $(CARGO) build $(CARGO_FLAGS)

build:
	$(LLVM_RUN) $(CARGO) build --release $(CARGO_FLAGS)

test: build-debug
	$(LLVM_RUN) target/debug/harness

install-debug: build-debug
	@mkdir -p $(INSTALL_DIR)
	cp target/debug/icy $(INSTALL_DIR)/icy
	cp target/debug/libruntime.a $(INSTALL_DIR)/libruntime.a

install: build
	@mkdir -p $(INSTALL_DIR)
	cp target/release/icy $(INSTALL_DIR)/icy
	cp target/release/libruntime.a $(INSTALL_DIR)/libruntime.a
