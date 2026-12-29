# Builds Pure, and installs it with its themes:
#
#     make && sudo make install
#
# Set PREFIX to install somewhere else, and DESTDIR to stage a package.

PREFIX ?= /usr/local
CARGO ?= cargo
CARGO_TARGET_DIR ?= target

BINDIR = $(DESTDIR)$(PREFIX)/bin
THEMEDIR = $(DESTDIR)$(PREFIX)/share/pure/themes

.PHONY: build install

build:
	$(CARGO) build --release --locked --bin pure

# Does not build anything, as root often has no Rust toolchain, and would leave
# files in the target folder that only root can change.
install:
	@test -f "$(CARGO_TARGET_DIR)/release/pure" || { echo "Run 'make' first." >&2; exit 1; }
	install -d "$(BINDIR)" "$(THEMEDIR)"
	install -m 755 "$(CARGO_TARGET_DIR)/release/pure" "$(BINDIR)"
	install -m 644 themes/*.toml "$(THEMEDIR)"
