# Builds the release exe and puts it in dist\ with a zip of every project file.
# Run from anywhere:  powershell -File tools\package.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
    if (git status --porcelain) { throw 'Commit your changes first, so the zip matches the repo.' }
    if (Test-Path 'C:\Strawberry\perl\bin') { $env:PATH = "C:\Strawberry\perl\bin;$env:PATH" }
    # Panic messages hold source paths. Shorten them so the public exe does not
    # show the builder's user name. These flags replace .cargo\config.toml, so
    # the static C runtime is repeated here.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
    $flags = '-Ctarget-feature=+crt-static', "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$root=app"
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    # The same for OpenSSL's C code. The doubled backslash keeps the closing
    # quote from being read as part of the path.
    $env:CL = "/d1trimfile:`"$root\\`""
    cargo build --release --locked -p over-short-dashboard
    if ($LASTEXITCODE) { throw 'The build failed.' }
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$root\target\release\over-short-dashboard.exe"))
    if ($text -match "Users[\\\/]+$([regex]::Escape($env:USERNAME))") { throw 'The exe still holds a personal folder path.' }
    if ($text -match '(?i)(vcruntime|msvcp)\w*\.dll') { throw 'The exe needs a Visual C++ runtime that a clean PC may not have.' }

    $version = (Select-String Cargo.toml -Pattern '^version = "(\d+\.\d+\.\d+)').Matches[0].Groups[1].Value -replace '\.0$'
    $name = "Overs-and-Shorts-Data-Dashboard-v$version"
    New-Item -ItemType Directory -Force dist | Out-Null
    $exe = "dist\$name.exe"
    Copy-Item target\release\over-short-dashboard.exe $exe -Force
    # git archive packs only tracked files, so no data or build output gets in.
    git archive --format=zip --prefix="$name/" --add-file=$exe -o "dist\$name.zip" HEAD
    if ($LASTEXITCODE) { throw 'The zip failed.' }
    Get-FileHash $exe, "dist\$name.zip" | Format-Table Hash, @{ n = 'File'; e = { Split-Path $_.Path -Leaf } } -AutoSize
}
finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS, Env:CL -ErrorAction SilentlyContinue
    Pop-Location
}
