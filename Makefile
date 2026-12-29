BLOOD ?= blood
PREFIX ?= $(HOME)/.local
BIN = build/blood-status-line
RUST = reference/rust/Cargo.toml

.PHONY: all reference check test bench install

all: $(BIN)

$(BIN): $(wildcard src/*.blood)
	mkdir -p build
	cd src && $(BLOOD) build --release -o ../$@

reference:
	cargo build --locked --release --manifest-path $(RUST)

check:
	cd src && $(BLOOD) check && $(BLOOD) lint && $(BLOOD) test

test: all check reference
	cargo test --locked --manifest-path $(RUST)
	python3 tests/parity.py

bench: all reference
	python3 tests/bench.py

install: all
	install -d "$(DESTDIR)$(PREFIX)/bin"
	install -m 755 $(BIN) "$(DESTDIR)$(PREFIX)/bin/blood-status-line"
