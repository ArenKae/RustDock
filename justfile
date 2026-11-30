set windows-shell := ["pwsh.exe", "-NoLogo", "-NoProfile", "-Command"]

# Day-to-day recipes for RustDock (Windows, PowerShell 7).

default:
    just --list

# -------------
# --- dev ---
# -------------

# Build in debug mode.
[group('dev')]
build:
    cargo build

# Build in release mode.
[group('dev')]
release:
    cargo build --release

# Run the dock in debug mode with a console; arguments pass through (--monitor, --config).
[group('dev')]
run *ARGS:
    cargo run -- {{ARGS}}

# --------------
# --- dist ---
# --------------

# Build the release and write the zip in dist/ with its SHA-256 and the VC++ runtime DLLs.
[group('dist')]
package *ARGS:
    ./tools/package.ps1 {{ARGS}}

# ---------------
# --- clean ---
# ---------------

# Delete only the throwaway test folders under target/, keeping the build caches.
[group('clean')]
clean:
    if (Test-Path target) { Get-ChildItem -Path target -Directory | Where-Object { $_.Name -like '*-check' -or $_.Name -in 'check', 'validation', 'ui-snapshot' } | Remove-Item -Recurse -Force }

# Delete all build output (cargo clean, also removes target/bench); the next build recompiles everything.
[group('clean')]
fclean:
    cargo clean