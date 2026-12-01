# 发版脚本：构建 → 打 tag → 推送 → 建 Release → 上传 exe 与校验和
#
# 用法：
#   .\scripts\release.ps1 v0.1.1
#   .\scripts\release.ps1 v0.1.1 -Notes "修复 xxx"
#
# 依赖：git 已登录（凭证里能取到 GitHub token，跟 git push 用的是同一个）

param(
    [Parameter(Mandatory = $true)][string]$Tag,
    [string]$Notes = ""
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$Repo = 'ABE9-mix/imageveil'

Write-Host "== 1/6 构建 ==" -ForegroundColor Cyan
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release
$exe = Join-Path $root 'target\release\imageveil.exe'
if (-not (Test-Path $exe)) { throw "构建产物不存在: $exe" }

Write-Host "== 2/6 自检 ==" -ForegroundColor Cyan
$st = Start-Process -FilePath $exe -ArgumentList @('--selftest', (Join-Path $root 'testdata\photos')) -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput "$env:TEMP\veil-st.txt"
Get-Content "$env:TEMP\veil-st.txt" -TotalCount 1
if ($st.ExitCode -ne 0) { throw "自检未通过，停止发版" }

Write-Host "== 3/6 打 tag 并推送 ==" -ForegroundColor Cyan
if (git tag -l $Tag) { throw "tag $Tag 已存在" }
git tag -a $Tag -m $Tag
git push origin main
git push origin $Tag

Write-Host "== 4/6 打包发布文件 ==" -ForegroundColor Cyan
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
Copy-Item $exe (Join-Path $dist 'imageveil.exe') -Force
$sha = (Get-FileHash (Join-Path $dist 'imageveil.exe') -Algorithm SHA256).Hash.ToLower()
$shaFile = Join-Path $dist "imageveil-$($Tag.TrimStart('v')).sha256"
[System.IO.File]::WriteAllText($shaFile, "$sha  imageveil.exe`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Host "sha256 = $sha"

Write-Host "== 5/6 取 token ==" -ForegroundColor Cyan
$cred = "protocol=https`nhost=github.com`n`n" | git credential fill 2>&1
$token = ($cred | Where-Object { $_ -match '^password=' }) -replace '^password=', ''
if (-not $token) { throw "取不到 GitHub 凭据，先手动 git push 一次" }
$H = @{ Authorization = "Bearer $token"; 'User-Agent' = 'imageveil-release'; 'Accept' = 'application/vnd.github+json' }

Write-Host "== 6/6 建 Release 并上传 ==" -ForegroundColor Cyan
if (-not $Notes) { $Notes = "见仓库 README 与 docs/ACCEPTANCE-REPORT.md。" }
$payload = @{ tag_name = $Tag; name = $Tag; body = $Notes; draft = $false; prerelease = $false } | ConvertTo-Json
$rel = Invoke-RestMethod -Method Post -Uri "https://api.github.com/repos/$Repo/releases" -Headers $H -ContentType 'application/json; charset=utf-8' -Body ([System.Text.Encoding]::UTF8.GetBytes($payload))
Write-Host "release: $($rel.html_url)"

foreach ($f in @((Join-Path $dist 'imageveil.exe'), $shaFile)) {
    $name = Split-Path $f -Leaf
    Write-Host "upload $name ..."
    $asset = Invoke-RestMethod -Method Post `
        -Uri "https://uploads.github.com/repos/$Repo/releases/$($rel.id)/assets?name=$name" `
        -Headers $H -ContentType 'application/octet-stream' -Body ([System.IO.File]::ReadAllBytes($f)) -TimeoutSec 300
    Write-Host ("  {0}  {1:N0} B  {2}" -f $asset.name, $asset.size, $asset.state)
}

Write-Host "`n完成：$($rel.html_url)" -ForegroundColor Green
