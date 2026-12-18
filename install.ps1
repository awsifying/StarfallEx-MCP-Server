param(
    [switch]$FromSource,
    [string]$Repo = $(if ($env:STARFALL_MCP_REPO) { $env:STARFALL_MCP_REPO } else { "awsifying/StarfallEx-MCP-Server" })
)

$ErrorActionPreference = "Stop"

function Add-ToUserPath {
    param([string]$Dir)
    if (-not $Dir -or -not (Test-Path $Dir)) { return }
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $userPath) { $userPath = "" }
    $entries = $userPath -split ';' | Where-Object { $_ -ne "" }
    if ($entries -notcontains $Dir) {
        $newPath = ($entries + $Dir) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        $env:Path = "$env:Path;$Dir"
        Write-Host "Added $Dir to your user PATH." -ForegroundColor Yellow
    }
}

function Ensure-Luacheck {
    if (Get-Command luacheck -ErrorAction SilentlyContinue) {
        Write-Host "luacheck is already installed." -ForegroundColor Green
        return
    }

    Write-Host "luacheck not found. Attempting automatic installation..." -ForegroundColor Cyan

    if (-not (Get-Command luarocks -ErrorAction SilentlyContinue)) {
        if (Get-Command scoop -ErrorAction SilentlyContinue) {
            Write-Host "Installing luarocks via scoop..." -ForegroundColor Cyan
            scoop install luarocks
        } elseif (Get-Command choco -ErrorAction SilentlyContinue) {
            Write-Host "Installing luarocks via chocolatey..." -ForegroundColor Cyan
            choco install luarocks -y
        }
    }

    if (Get-Command luarocks -ErrorAction SilentlyContinue) {
        Write-Host "Installing luacheck via luarocks..." -ForegroundColor Cyan
        luarocks install luacheck
        $luarocksBin = Join-Path $env:APPDATA "luarocks\bin"
        Add-ToUserPath -Dir $luarocksBin
    }

    if (Get-Command luacheck -ErrorAction SilentlyContinue) {
        Write-Host "luacheck installed successfully." -ForegroundColor Green
    } else {
        Write-Warning "Could not auto-install luacheck (luarocks/scoop/choco not found). The 'check_sf_code' tool needs luacheck: install LuaRocks and run 'luarocks install luacheck'."
    }
}

if ($FromSource) {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        Write-Error "Rust (cargo) is not installed or not on PATH. Install it from https://rustup.rs and try again."
        exit 1
    }

    $localCargoToml = if ($PSScriptRoot) { Join-Path $PSScriptRoot "Cargo.toml" } else { "" }
    if ($localCargoToml -and (Test-Path $localCargoToml)) {
        Write-Host "Building starfallex-mcp-server from local repository..." -ForegroundColor Cyan
        cargo install --path $PSScriptRoot --force
    } else {
        Write-Host "Building starfallex-mcp-server from https://github.com/$Repo.git ..." -ForegroundColor Cyan
        cargo install --git "https://github.com/$Repo.git" --force
    }

    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $binPath = Join-Path $env:USERPROFILE ".cargo\bin\starfallex-mcp-server.exe"
} else {
    $installDir = Join-Path $env:LOCALAPPDATA "Programs\starfallex-mcp-server"
    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
    $binPath = Join-Path $installDir "starfallex-mcp-server.exe"
    $downloadUrl = "https://github.com/$Repo/releases/latest/download/starfallex-mcp-server-windows-x86_64.exe"

    Write-Host "Downloading starfallex-mcp-server from $downloadUrl ..." -ForegroundColor Cyan
    $ProgressPreference = 'SilentlyContinue'
    try {
        Invoke-WebRequest -Uri $downloadUrl -UseBasicParsing -OutFile $binPath
    } catch {
        Write-Error "Failed to download prebuilt binary from $downloadUrl. Make sure a GitHub Release exists (or run with -FromSource if Rust is installed). Details: $_"
        exit 1
    }

    Add-ToUserPath -Dir $installDir
}

Ensure-Luacheck

Write-Host ""
Write-Host "Installed successfully: $binPath" -ForegroundColor Green
Write-Host "To connect your MCP client, see the setup guide in the repository:"
Write-Host "https://github.com/$Repo#mcp-client-configuration" -ForegroundColor Cyan
