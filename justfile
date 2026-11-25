install:
	cargo install --path . --bin weresocool

build:
	cargo build

build-release:
	cargo build --release

release-macos: 
	./scripts/package_macos.sh

release-cargo:
	cargo-smart-release smart-release --bump patch

format-ci:
	cargo fmt --all --check

clippy:
	# cargo +nightly clippy --all-targets -- -D warnings
	cargo clippy --all-targets -- -D warnings

test:
	cargo test --workspace --release
	just test_snapshot

test_generated:
	cargo test --release _generated

test_snapshot:
	cargo run --release --features testing --example snapshot
test_rehash:
	cargo run --release --features testing --example snapshot -- --rehash

check-licenses: 
  cargo deny check licenses --hide-inclusion-graph

test-github-actions:
	act


# Every feature/target combination a consumer builds. Run after touching
# Cargo features or public modules.
check-all: check-each
	cargo check --workspace --all-targets
	cargo check -p weresocool --features testing --example snapshot
	cargo check -p weresocool --features ui
	cargo check -p weresocool --no-default-features --features app
	cargo check -p weresocool --no-default-features --features wasm
	cargo check -p weresocool --no-default-features --features wasm --target aarch64-apple-ios
	cargo check -p weresocool --no-default-features --features wasm --target wasm32-unknown-unknown

# Each workspace crate on its own. A workspace-wide check unifies features
# across members, so a crate that leans on a feature only a sibling turns on
# passes there and fails for a consumer that depends on it alone.
check-each:
	@for c in $(cargo metadata --format-version 1 --no-deps | python3 -c "import json,sys; print(' '.join(p['name'] for p in json.load(sys.stdin)['packages']))"); do echo "check -p $c"; cargo check --quiet -p "$c" || exit 1; done

# Unique crates in the native default build and in the iOS/wasm library build.
deps:
	@echo "native default: $(cargo tree -e normal --prefix none | sort -u | wc -l | tr -d ' ')"
	@echo "ios/wasm lib:   $(cargo tree -p weresocool -e normal --prefix none --no-default-features --features wasm --target aarch64-apple-ios | sort -u | wc -l | tr -d ' ')"
	@echo "with ui:        $(cargo tree -p weresocool -e normal --prefix none --features ui | sort -u | wc -l | tr -d ' ')"

# Direct dependencies of a workspace crate and how many crates each pulls in.
dep-costs crate="weresocool":
	@for c in $(cargo metadata --format-version 1 --no-deps | python3 -c "import json,sys; ps={p['name']:p for p in json.load(sys.stdin)['packages']}; print(' '.join(sorted({d['name'] for d in ps['{{crate}}']['dependencies'] if d['kind'] is None})))"); do printf "%-28s %s\n" "$c" "$(cargo tree -e normal -p "$c" --prefix none 2>/dev/null | sort -u | wc -l | tr -d ' ')"; done | sort -k2 -rn
