# Випустити нову версію:  .\release.ps1 0.2.0
# Змінює версію в Cargo.toml, робить коміт і тег v0.2.0 та відправляє на GitHub.
# Далі GitHub Actions сам збере eft_helper.exe і створить реліз.
param([Parameter(Mandatory = $true)][string]$Version)

$ErrorActionPreference = 'Stop'
function Invoke-Checked([string]$what, [scriptblock]$cmd) {
    # cargo і git пишуть хід роботи в stderr; у PowerShell 5.1 з 'Stop' це стало б помилкою.
    $ErrorActionPreference = 'Continue'
    & $cmd 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { throw "$what — не вдалося (код $LASTEXITCODE)" }
}

# Якщо окремого Git немає, взяти той, що йде разом з GitHub Desktop.
if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    $desktopGit = Get-ChildItem "$env:LOCALAPPDATA\GitHubDesktop\app-*\resources\app\git\cmd\git.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $desktopGit) { throw "Не знайдено git. Встановіть Git або GitHub Desktop." }
    $env:PATH = "$($desktopGit.DirectoryName);$env:PATH"
}
if (-not (git remote)) { throw "Репозиторій ще не опубліковано на GitHub (Publish repository у GitHub Desktop)." }
$Version = $Version.TrimStart('v')
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Версія має бути на кшталт 0.2.0" }
if (git status --porcelain) { throw "Є незакомічені зміни. Спершу зробіть коміт (наприклад, у GitHub Desktop)." }
$tagExists = [bool](git tag --list "v$Version")
if ($tagExists -and (git rev-parse "v$Version^{commit}") -ne (git rev-parse HEAD)) { throw "Тег v$Version уже є на іншому коміті. Візьміть новішу версію." }

$tomlPath = (Resolve-Path Cargo.toml).Path
$old = [IO.File]::ReadAllText($tomlPath)
$re = [regex]'(?m)^version\s*=\s*"[^"]*"'
$new = $re.Replace($old, "version = `"$Version`"", 1)

if (-not $tagExists -and $new -ne $old) {
    [IO.File]::WriteAllText($tomlPath, $new, (New-Object Text.UTF8Encoding $false))
    # Оновлює Cargo.lock і перевіряє, що код збирається (не чіпає .exe, тож можна не закривати програму).
    Invoke-Checked "Перевірка збірки" { cargo check --release }
    Invoke-Checked "Коміт" { git add Cargo.toml Cargo.lock; git commit -m "Версія $Version" }
}
# Анотований тег: GitHub Desktop відправляє такі разом з комітами (Push origin).
if (-not $tagExists) { Invoke-Checked "Тег" { git tag -a "v$Version" -m "Версія $Version" } }
$ErrorActionPreference = 'Continue'
git push --follow-tags origin HEAD 2>&1 | ForEach-Object { "$_" }
if ($LASTEXITCODE -ne 0) {
    Write-Host ""
    Write-Host "Git не зміг увійти в GitHub (вхід зберігає лише GitHub Desktop). Версію змінено й закомічено локально." -ForegroundColor Yellow
    git tag -d "v$Version" | Out-Null   # GitHub Desktop відправляє лише теги, створені в ньому
    Write-Host "У GitHub Desktop:" -ForegroundColor Yellow
    Write-Host "  1. Push origin (відправити коміт, якщо він є)." -ForegroundColor Yellow
    Write-Host "  2. History → правий клік на верхньому коміті → Create Tag… → v$Version → Create Tag." -ForegroundColor Yellow
    Write-Host "  3. Push origin ще раз — тег піде на GitHub і почнеться збірка релізу." -ForegroundColor Yellow
    exit 1
}

$repo = (git remote get-url origin) -replace '.*github.com[:/]', '' -replace '\.git$', ''
Write-Host "Готово. Реліз збирається тут: https://github.com/$repo/actions"