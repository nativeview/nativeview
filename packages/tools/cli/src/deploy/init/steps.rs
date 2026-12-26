//! GitHub Actions workflow step emitters for pinned `nv` CLI bootstrapping, platform packaging
//! toolchains, and secure certificate/keystore decoding (`nv deploy init`).

use std::fmt::Write as _;

/// Pinned `nativeview-cli` crate version bootstrapped inside generated CI workflows.
const PINNED_NV_CLI_VERSION: &str = env!("CARGO_PKG_VERSION");

pub(super) fn write_nv_cli_bootstrap(out: &mut String) {
    let _ = writeln!(out, "      - name: Install pinned nv CLI");
    let _ = writeln!(out, "        shell: bash");
    let _ = writeln!(out, "        run: |");
    let _ = writeln!(out, "          set -euo pipefail");
    let _ = writeln!(out, "          if [ -f packages/tools/cli/Cargo.toml ]; then");
    let _ = writeln!(out, "            cargo build --locked --release -p nativeview-cli --bin nv");
    let _ = writeln!(out, "            export PATH=\"$(pwd)/target/release:$PATH\"");
    let _ = writeln!(out, "            echo \"$(pwd)/target/release\" >> \"$GITHUB_PATH\"");
    let _ = writeln!(out, "          else");
    let _ = writeln!(
        out,
        "            cargo install --locked nativeview-cli --version {PINNED_NV_CLI_VERSION} --bin nv"
    );
    let _ = writeln!(out, "          fi");
    let _ = writeln!(out, "          nv --version");
}

pub(super) fn write_platform_toolchain_setup(out: &mut String, platform: &str) {
    match platform {
        "macos" | "ios" => {
            let _ = writeln!(out, "      - name: Verify Apple packaging tools");
            let _ = writeln!(out, "        shell: bash");
            let _ = writeln!(out, "        run: |");
            let _ = writeln!(out, "          set -euo pipefail");
            let _ = writeln!(out, "          command -v hdiutil pkgbuild xcrun >/dev/null");
            if platform == "ios" {
                let _ = writeln!(out, "          command -v xcodebuild >/dev/null");
                let _ = writeln!(out, "          rustup target add aarch64-apple-ios");
            }
        }
        "linux" => {
            let _ = writeln!(out, "      - name: Install Linux packaging tools (appimagetool)");
            let _ = writeln!(out, "        shell: bash");
            let _ = writeln!(out, "        run: |");
            let _ = writeln!(out, "          set -euo pipefail");
            let _ = writeln!(out, "          mkdir -p \"$RUNNER_TEMP/bin\"");
            let _ = writeln!(
                out,
                "          curl -fsSL https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage -o \"$RUNNER_TEMP/bin/appimagetool\""
            );
            let _ = writeln!(out, "          chmod +x \"$RUNNER_TEMP/bin/appimagetool\"");
            let _ = writeln!(out, "          echo \"$RUNNER_TEMP/bin\" >> \"$GITHUB_PATH\"");
        }
        "windows" => {
            let _ = writeln!(out, "      - name: Locate Windows SDK packaging tools (MakeAppx)");
            let _ = writeln!(out, "        shell: pwsh");
            let _ = writeln!(out, "        run: |");
            let _ = writeln!(
                out,
                "          $kitBin = Get-ChildItem 'C:\\Program Files (x86)\\Windows Kits\\10\\bin\\*\\x64\\MakeAppx.exe' -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1"
            );
            let _ = writeln!(
                out,
                "          if (-not $kitBin) {{ throw 'Windows SDK MakeAppx.exe not found on runner' }}"
            );
            let _ = writeln!(
                out,
                "          Add-Content -Path $env:GITHUB_PATH -Value $kitBin.DirectoryName"
            );
        }
        "android" => {
            let _ = writeln!(out, "      - name: Set up JDK 17 for Android packaging");
            let _ = writeln!(out, "        uses: actions/setup-java@v4");
            let _ = writeln!(out, "        with:");
            let _ = writeln!(out, "          distribution: temurin");
            let _ = writeln!(out, "          java-version: \"17\"");
            let _ = writeln!(out, "      - name: Verify Android SDK, NDK, and Rust targets");
            let _ = writeln!(out, "        shell: bash");
            let _ = writeln!(out, "        run: |");
            let _ = writeln!(out, "          set -euo pipefail");
            let _ = writeln!(
                out,
                "          rustup target add aarch64-linux-android x86_64-linux-android"
            );
            let _ = writeln!(out, "          test -n \"${{ANDROID_HOME:-${{ANDROID_SDK_ROOT:-}}}}\"");
            let _ = writeln!(
                out,
                "          test -n \"${{ANDROID_NDK_HOME:-${{ANDROID_NDK_LATEST_HOME:-}}}}\""
            );
        }
        "web" => {
            let _ = writeln!(out, "      - name: Add WebAssembly Rust target");
            let _ = writeln!(out, "        shell: bash");
            let _ = writeln!(out, "        run: rustup target add wasm32-unknown-unknown");
        }
        _ => {}
    }
}

pub(super) fn write_platform_signing_setup(out: &mut String, platform: &str) {
    match platform {
        "macos" | "ios" => {
            let _ = writeln!(out, "      - name: Import Apple signing certificate");
            let _ = writeln!(out, "        shell: bash");
            let _ = writeln!(out, "        env:");
            let _ = writeln!(
                out,
                "          NV_APPLE_CERT_P12_BASE64: ${{{{ secrets.NV_APPLE_CERT_P12_BASE64 }}}}"
            );
            let _ = writeln!(
                out,
                "          NV_APPLE_CERT_PASSWORD: ${{{{ secrets.NV_APPLE_CERT_PASSWORD }}}}"
            );
            let _ = writeln!(out, "        run: |");
            let _ = writeln!(out, "          set -euo pipefail");
            let _ = writeln!(out, "          if [ -n \"${{NV_APPLE_CERT_P12_BASE64:-}}\" ]; then");
            let _ = writeln!(out, "            umask 077");
            let _ = writeln!(out, "            p12_path=\"$RUNNER_TEMP/apple-cert.p12\"");
            let _ = writeln!(out, "            kc_path=\"$RUNNER_TEMP/nv-signing.keychain-db\"");
            let _ = writeln!(out, "            kc_pass=\"$(openssl rand -hex 24)\"");
            let _ = writeln!(
                out,
                "            printf '%s' \"$NV_APPLE_CERT_P12_BASE64\" | base64 --decode > \"$p12_path\""
            );
            let _ = writeln!(out, "            chmod 0600 \"$p12_path\"");
            let _ = writeln!(out, "            security create-keychain -p \"$kc_pass\" \"$kc_path\"");
            let _ = writeln!(out, "            security set-keychain-settings -lut 21600 \"$kc_path\"");
            let _ = writeln!(out, "            security unlock-keychain -p \"$kc_pass\" \"$kc_path\"");
            let _ = writeln!(
                out,
                "            security import \"$p12_path\" -P \"$NV_APPLE_CERT_PASSWORD\" -A -t cert -f pkcs12 -k \"$kc_path\""
            );
            let _ = writeln!(
                out,
                "            security set-key-partition-list -S apple-tool:,apple: -k \"$kc_pass\" \"$kc_path\""
            );
            let _ = writeln!(
                out,
                "            security list-keychains -d user -s \"$kc_path\" login.keychain-db"
            );
            let _ = writeln!(out, "            rm -f \"$p12_path\"");
            let _ = writeln!(out, "            echo \"NV_SIGN_APPLE_KEYCHAIN=$kc_path\" >> \"$GITHUB_ENV\"");
            let _ = writeln!(out, "          fi");
        }
        "windows" => {
            let _ = writeln!(out, "      - name: Decode Windows Authenticode certificate");
            let _ = writeln!(out, "        shell: bash");
            let _ = writeln!(out, "        env:");
            let _ = writeln!(
                out,
                "          NV_WINDOWS_PFX_BASE64: ${{{{ secrets.NV_WINDOWS_PFX_BASE64 }}}}"
            );
            let _ = writeln!(out, "        run: |");
            let _ = writeln!(out, "          set -euo pipefail");
            let _ = writeln!(out, "          if [ -n \"${{NV_WINDOWS_PFX_BASE64:-}}\" ]; then");
            let _ = writeln!(out, "            umask 077");
            let _ = writeln!(out, "            pfx_path=\"$RUNNER_TEMP/windows-cert.pfx\"");
            let _ = writeln!(
                out,
                "            printf '%s' \"$NV_WINDOWS_PFX_BASE64\" | base64 --decode > \"$pfx_path\""
            );
            let _ = writeln!(out, "            chmod 0600 \"$pfx_path\"");
            let _ = writeln!(out, "            echo \"NV_SIGN_WINDOWS_PFX=$pfx_path\" >> \"$GITHUB_ENV\"");
            let _ = writeln!(out, "          fi");
        }
        "android" => {
            let _ = writeln!(out, "      - name: Decode Android release keystore");
            let _ = writeln!(out, "        shell: bash");
            let _ = writeln!(out, "        env:");
            let _ = writeln!(
                out,
                "          NV_ANDROID_KEYSTORE_BASE64: ${{{{ secrets.NV_ANDROID_KEYSTORE_BASE64 }}}}"
            );
            let _ = writeln!(out, "        run: |");
            let _ = writeln!(out, "          set -euo pipefail");
            let _ = writeln!(out, "          if [ -n \"${{NV_ANDROID_KEYSTORE_BASE64:-}}\" ]; then");
            let _ = writeln!(out, "            umask 077");
            let _ = writeln!(out, "            ks_path=\"$RUNNER_TEMP/android-release.keystore\"");
            let _ = writeln!(
                out,
                "            printf '%s' \"$NV_ANDROID_KEYSTORE_BASE64\" | base64 --decode > \"$ks_path\""
            );
            let _ = writeln!(out, "            chmod 0600 \"$ks_path\"");
            let _ = writeln!(
                out,
                "            echo \"NV_SIGN_ANDROID_KEYSTORE=$ks_path\" >> \"$GITHUB_ENV\""
            );
            let _ = writeln!(out, "          fi");
        }
        _ => {}
    }
}
