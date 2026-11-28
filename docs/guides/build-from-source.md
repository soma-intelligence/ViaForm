# How do I build ViaForm from source?

Clone the repository with its engine submodules, build the Rust bridge
(`scripts/build-bridge.sh`), then generate the Xcode project (`xcodegen generate` in `apple/`)
and run the Mac or iPad app from Xcode. Rust is always required because the apps link the
shared Rust core. There is no published binary release yet, so building is the way to run
ViaForm today. (The Electron app for Windows and Linux was removed on 2026-11-27.)

## 1. Get the code

```bash
git clone https://github.com/soma-intelligence/ViaForm.git
cd ViaForm
git submodule update --init --recursive
```

This fetches `engines/solidcraft` and `engines/pcbcraft`. The root `Cargo.toml` points at
crates and vendored patches inside them, so nothing builds without the submodules.

## 2. Apple apps (macOS, iPad, iPhone)

Prerequisites: Xcode 26 with Swift 6, [XcodeGen](https://github.com/yonaskolb/XcodeGen), a
stable Rust toolchain (the workspace uses edition 2024) and three Rust targets.

```bash
rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim
brew install xcodegen
scripts/build-bridge.sh            # or: scripts/build-bridge.sh debug
cd apple
xcodegen generate
open ViaForm.xcodeproj
```

`scripts/build-bridge.sh` builds `bridge/` (`viaform-ffi`, a static library) for the three
targets. The Xcode project (from `apple/project.yml`) links `-lviaform_ffi` from
`target/<triple>/release`, so rerun the script after any Rust change.

| Target | Platform | Notes |
|---|---|---|
| `ViaForm-macOS` | macOS 26+, arm64 only | Ad hoc signing (`CODE_SIGN_IDENTITY: "-"`), runs locally |
| `ViaForm-iOS` | iOS and iPadOS 26+ | Set your own team under Signing to run on a device; the simulator build excludes x86_64 |

Both build an app named ViaForm. Launch arguments: `--selftest` runs the tool paths end to end
and exits; `--sample` opens the bracket sample. The README lists every flag.

## 3. Run the tests

```bash
cargo test --release --workspace
```

`.github/workflows/ci.yml` runs this on macOS (it skips four wall-clock tests, listed in the
workflow), then builds the bridge, generates the project and builds `ViaForm-macOS` and
`ViaForm-iOS` for the simulator with `CODE_SIGNING_ALLOWED=NO`. Run the app's `--selftest`
before a change as well.

## Troubleshooting

- **Cargo cannot find `engines/solidcraft/crates/engine`**: the submodules are missing. Run
  `git submodule update --init --recursive`.
- **Xcode: library not found for `-lviaform_ffi`**: run `scripts/build-bridge.sh` first,
  with the matching profile (the project searches `release`).

## Related

- [Architecture of the Rust core and FFI](architecture-rust-core-ffi.md)
- [Open source CAD for Mac](open-source-cad-for-mac.md)
- [AGENTS.md](../../AGENTS.md)
- [README](../../README.md)
