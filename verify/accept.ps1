# -*- coding: utf-8 -*-
"""一键验收：跑 CLI 用例并收集输出（GUI 子系统程序必须用 -Wait 等待）。"""
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\release\imageveil.exe'
$out = Join-Path $root 'testdata\acc'
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $out | Out-Null

function Invoke-Veil {
    param([string]$Name, [string[]]$Arguments)
    $o = Join-Path $out ($Name + ".out.txt")
    $e = Join-Path $out ($Name + ".err.txt")
    $p = Start-Process -FilePath $exe -ArgumentList $Arguments -Wait -PassThru `
        -RedirectStandardOutput $o -RedirectStandardError $e -WindowStyle Hidden
    $text = if (Test-Path $o) { (Get-Content $o -Raw) } else { '' }
    $err = if (Test-Path $e) { (Get-Content $e -Raw) } else { '' }
    Write-Host ("[{0}] exit={1}" -f $Name, $p.ExitCode)
    if ($text) { Write-Host ("  " + $text.Trim()) }
    if ($err) { Write-Host ("  stderr: " + $err.Trim()) }
    return [pscustomobject]@{ Name = $Name; Exit = $p.ExitCode; Out = $text; Err = $err }
}

$photos = Join-Path $root 'testdata\photos'
$mixed = Join-Path $root 'testdata\mixed'
$batchOut = Join-Path $out 'batch-out'
$batchBack = Join-Path $out 'batch-back'
$mixedOut = Join-Path $out 'mixed-out'
New-Item -ItemType Directory -Force -Path $batchOut, $batchBack, $mixedOut | Out-Null

$results = @()
$results += Invoke-Veil -Name 'ACC-32-selftest' -Arguments @('--selftest', $photos, (Join-Path $out 'selftest.txt'))
$results += Invoke-Veil -Name 'ACC-10-batch-seal' -Arguments @('--batch-seal', $photos, $batchOut, 'combo', '16', 'pw-123')
$results += Invoke-Veil -Name 'ACC-11-batch-reveal' -Arguments @('--batch-reveal', $batchOut, $batchBack, 'pw-123')
$results += Invoke-Veil -Name 'ACC-12-mixed' -Arguments @('--batch-seal', $mixed, $mixedOut, 'combo', '16', '')

Write-Host "`n--- 产物计数 ---"
$sealed = (Get-ChildItem $batchOut -Filter '*.veil.png' -ErrorAction SilentlyContinue).Count
$restored = (Get-ChildItem $batchBack -Filter '*.restored.png' -ErrorAction SilentlyContinue).Count
$mixedFiles = (Get-ChildItem $mixedOut -Filter '*.veil.png' -ErrorAction SilentlyContinue).Count
Write-Host "batch-out: $sealed 个 .veil.png / batch-back: $restored 个 .restored.png / mixed-out: $mixedFiles 个"

Write-Host "`n--- ACC-11 像素比对 ---"
$py = (Get-Command py -ErrorAction SilentlyContinue).Source
if (-not $py) { $py = (Get-Command python).Source }
& $py (Join-Path $root 'verify\compare_dirs.py') $photos $batchBack '.png' '.restored.png'
$cmp = $LASTEXITCODE

Write-Host "`n--- 汇总 ---"
$results | ForEach-Object { "{0,-22} exit={1}" -f $_.Name, $_.Exit }
"像素比对 exit=$cmp"
