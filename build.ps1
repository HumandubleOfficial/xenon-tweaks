# Builds at idle priority on 3 threads, so games stay smooth. Usage: .\build.ps1 build --release
(Get-Process -Id $PID).PriorityClass = 'Idle'
$env:CARGO_BUILD_JOBS = 3
# The first flag puts the C runtime in the exe, so it starts on PCs without the Visual C++ package.
# The others keep this PC's folder names, and with them the user name, out of the exe.
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-Ctarget-feature=+crt-static'
    "--remap-path-prefix=$env:USERPROFILE\.cargo=cargo"
    "--remap-path-prefix=$PSScriptRoot=xenon"
) -join [char]0x1f
cargo @args
exit $LASTEXITCODE
