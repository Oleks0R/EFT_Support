# Випустити нову версію:  .\release.ps1 0.2.0
# Змінює версію в Cargo.toml, робить коміт і тег v0.2.0 та відправляє на GitHub.
# Далі GitHub Actions сам збере eft_helper.exe і створить реліз.
param([Parameter(Mandatory = $true)][string]$Version)

$ErrorActionPreference = 'Stop'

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
if (git status --porcelain) { throw "Є незакомічені зміни. Спершу зробіть коміт." }

$toml = Get-Content Cargo.toml -Raw -Encoding utf8
$re = [regex]'(?m)^version\s*=\s*"[^"]*"'
$toml = $re.Replace($toml, "version = `"$Version`"", 1)
[IO.File]::WriteAllText((Resolve-Path Cargo.toml), $toml, (New-Object Text.UTF8Encoding $false))

cargo build --release   # оновлює Cargo.lock і перевіряє, що все збирається
if ($LASTEXITCODE -ne 0) { throw "Збірка не вдалася" }

git add Cargo.toml Cargo.lock
git commit -m "Версія $Version"
git tag "v$Version"
git push
git push origin "v$Version"
Write-Host "Готово. Реліз збирається тут: https://github.com/$((git remote get-url origin) -replace '.*github.com[:/]','' -replace '\.git$','')/actions"
