name: Tessera CI & Cross-Platform Release

on: push: branches: \[main\] tags: \["v\*"\] pull_request: branches: \[main\]

env: CARGO_TERM_COLOR: always RUST_BACKTRACE: 1

jobs:

# ---------------------------------------------------------------------------

# 1. Linux-First Static-Fire Verification (Primary Production Target)

# ---------------------------------------------------------------------------

static-fire-linux: name: Static-Fire Test Stand (Linux) runs-on: ubuntu-latest steps: - name: Checkout repository uses: actions/checkout@v4

```
  - name: Install Rust toolchain
    uses: dtolnay/rust-toolchain@stable
    with:
      components: clippy, rustfmt

  - name: Cache Cargo registry & build
    uses: Swatinem/rust-cache@v2

  - name: Format & Lint Gate
    run: |
      cargo fmt --all -- --check
      cargo clippy --all-targets -- -D warnings

  - name: Run Unit, Security Red-Team & E2E Tests
    run: cargo test --verbose

  - name: Run ACID SIGKILL Crash Fuzzer & Latency Gate
    run: |
      cargo test --release --test acid_fuzz -- --nocapture
      cargo test --release --test latency_gate -- --nocapture
```

# ---------------------------------------------------------------------------

# 2. Windows & macOS Parity Checks (Catch File-Locking & Path Bugs Early)

# ---------------------------------------------------------------------------

parity-tests: name: OS Parity Tests (\${{ matrix.os }}) runs-on: \${{ matrix.os }} strategy: fail-fast: false matrix: os: \[windows-latest, macos-latest\] steps: - name: Checkout repository uses: actions/checkout@v4

```
  - name: Install Rust toolchain
    uses: dtolnay/rust-toolchain@stable

  - name: Cache Cargo registry & build
    uses: Swatinem/rust-cache@v2

  - name: Run Cross-Platform Test Suite
    run: cargo test --verbose
```

# ---------------------------------------------------------------------------

# 3. 4-Target Cross-Compilation Matrix (Static Linux musl + Win + macOS)

# ---------------------------------------------------------------------------

build-binaries: name: Build (\${{ matrix.target }}) needs: \[static-fire-linux, parity-tests\] runs-on: \${{ matrix.os }} strategy: fail-fast: false matrix: include: - target: x86_64-unknown-linux-musl os: ubuntu-latest use_zigbuild: true bin_name: tessera archive: tar.gz - target: aarch64-unknown-linux-musl os: ubuntu-latest use_zigbuild: true bin_name: tessera archive: tar.gz - target: x86_64-pc-windows-msvc os: windows-latest use_zigbuild: false bin_name: tessera.exe archive: zip - target: aarch64-apple-darwin os: macos-latest use_zigbuild: false bin_name: tessera archive: tar.gz steps: - name: Checkout repository uses: actions/checkout@v4

```
  - name: Install Rust toolchain & target
    uses: dtolnay/rust-toolchain@stable
    with:
      targets: ${{ matrix.target }}

  - name: Cache Cargo registry & build
    uses: Swatinem/rust-cache@v2
    with:
      key: ${{ matrix.target }}

  - name: Install Zig & cargo-zigbuild (Linux musl static builds)
    if: matrix.use_zigbuild
    uses: mlugg/setup-zig@v1
    with:
      version: 0.13.0

  - name: Install cargo-zigbuild
    if: matrix.use_zigbuild
    run: cargo install --locked cargo-zigbuild

  - name: Build static Linux musl binary
    if: matrix.use_zigbuild
    run: cargo zigbuild --release --target ${{ matrix.target }}

  - name: Build native binary (Windows / macOS)
    if: "!matrix.use_zigbuild"
    run: cargo build --release --target ${{ matrix.target }}

  - name: Verify static linkage on Linux musl
    if: matrix.target == 'x86_64-unknown-linux-musl'
    run: |
      file target/${{ matrix.target }}/release/tessera
      ldd target/${{ matrix.target }}/release/tessera || true

  - name: Package release archive (Unix)
    if: matrix.archive == 'tar.gz'
    run: |
      mkdir -p dist
      tar -czf dist/tessera-${{ matrix.target }}.tar.gz \
        -C target/${{ matrix.target }}/release ${{ matrix.bin_name }}

  - name: Package release archive (Windows)
    if: matrix.archive == 'zip'
    shell: pwsh
    run: |
      New-Item -ItemType Directory -Force -Path dist | Out-Null
      Compress-Archive `
        -Path target/${{ matrix.target }}/release/${{ matrix.bin_name }} `
        -DestinationPath dist/tessera-${{ matrix.target }}.zip

  - name: Upload build artifact
    uses: actions/upload-artifact@v4
    with:
      name: tessera-${{ matrix.target }}
      path: dist/*
```

# ---------------------------------------------------------------------------

# 4. Publish GitHub Release on Version Tags (v\*)

# ---------------------------------------------------------------------------

publish-release: name: Publish GitHub Release needs: \[build-binaries\] if: startsWith(github.ref, 'refs/tags/v') runs-on: ubuntu-latest permissions: contents: write steps: - name: Download all artifacts uses: actions/download-artifact@v4 with: path: artifacts merge-multiple: true

```
  - name: Generate SHA256 checksums
    run: |
      cd artifacts
      sha256sum * > checksums.txt

  - name: Create GitHub Release
    uses: softprops/action-gh-release@v2
    with:
      generate_release_notes: true
      files: artifacts/*
```