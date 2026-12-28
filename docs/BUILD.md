# Building TK Share

## PC program (`pc/`, Rust)

- Needs Rust (edition 2024) with the `x86_64-pc-windows-gnu` toolchain, and `windres` from MinGW-w64 on the PATH.
- Build: `cargo build --release`. The result is `target/release/tk-share.exe`.
- Tests, with a fake phone and several attackers: `cargo test`.
- `--data <folder>` runs a second copy with its own keys, for testing.
- If the project path contains non-English letters, the linker may fail. Set `target-dir` in `pc/.cargo/config.toml` to a plain path.

## Phone app (`android/`, Kotlin)

- Needs JDK 17 or newer and the Android SDK (platform 36). Put `sdk.dir=...` in `android/local.properties`.
- Two versions with the same id and key:
  - `view` only shows the screen and has no accessibility service. This is the APK people download.
  - `control` adds the service. The PC program installs it over `view`.
- Build: `./gradlew assembleViewRelease assembleControlRelease`.
- Tests of the real phone code against the real PC code: first `cargo build --example peer` in `pc/`, then `./gradlew testViewDebugUnitTest`.
- Release signing reads `~/.tk-share/signing.properties` (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`). Without that file the build uses the local debug key. Never commit either file.

## Release files

- `TK-Share_X.Y.Z_android.apk`: the `view` release APK.
- `TK-Share_X.Y.Z_windows.zip`:
  - `TK Share.exe`
  - `Kontrol eklentisi/kontrol.apk`: the `control` release APK
  - `Kontrol eklentisi/adb.exe`, `AdbWinApi.dll`, `AdbWinUsbApi.dll`
  - `KULLANIM.md`, `THIRD-PARTY.md`

## Things that must change together

`pc/src/protocol.rs`, `pc/src/crypto.rs` and `android/app/src/main/kotlin/com/tkshare/app/core/`.
