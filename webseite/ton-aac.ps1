# Macht aus einer WAV eine AAC-Datei (.m4a) mit den Bordmitteln von Windows: MediaTranscoder aus WinRT, sonst nichts.
#   powershell -NoProfile -ExecutionPolicy Bypass -File ton-aac.ps1 -Quelle <wav> -Ziel <m4a> [-Bitrate 192000]
# Reines ASCII: PowerShell 5.1 liest die Datei ohne BOM als ANSI.
param([Parameter(Mandatory = $true)][string]$Quelle, [Parameter(Mandatory = $true)][string]$Ziel, [int]$Bitrate = 192000)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
[void][Windows.Media.Transcoding.MediaTranscoder, Windows.Media.Transcoding, ContentType = WindowsRuntime]
[void][Windows.Media.Transcoding.PrepareTranscodeResult, Windows.Media.Transcoding, ContentType = WindowsRuntime]
[void][Windows.Media.MediaProperties.MediaEncodingProfile, Windows.Media.MediaProperties, ContentType = WindowsRuntime]
$hilfe = [System.WindowsRuntimeSystemExtensions].GetMethods()
$mitWert = ($hilfe | Where-Object { $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetGenericArguments().Count -eq 1 -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
$mitStand = ($hilfe | Where-Object { $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncActionWithProgress`1' })[0]
function Wait-Wert($auftrag, [Type]$art) { $t = $mitWert.MakeGenericMethod($art).Invoke($null, @($auftrag)); $t.Wait(); $t.Result }

$Quelle = (Resolve-Path -LiteralPath $Quelle).Path
$ordner = (Resolve-Path -LiteralPath (Split-Path -Parent $Ziel)).Path
$ein = Wait-Wert ([Windows.Storage.StorageFile]::GetFileFromPathAsync($Quelle)) ([Windows.Storage.StorageFile])
$fach = Wait-Wert ([Windows.Storage.StorageFolder]::GetFolderFromPathAsync($ordner)) ([Windows.Storage.StorageFolder])
$aus = Wait-Wert ($fach.CreateFileAsync((Split-Path -Leaf $Ziel), [Windows.Storage.CreationCollisionOption]::ReplaceExisting)) ([Windows.Storage.StorageFile])
$profil = [Windows.Media.MediaProperties.MediaEncodingProfile]::CreateM4a([Windows.Media.MediaProperties.AudioEncodingQuality]::High)
$profil.Audio.Bitrate = [uint32]$Bitrate; $profil.Audio.SampleRate = [uint32]48000; $profil.Audio.ChannelCount = [uint32]2
$geraet = New-Object Windows.Media.Transcoding.MediaTranscoder
$geraet.AlwaysReencode = $true
$plan = Wait-Wert ($geraet.PrepareFileTranscodeAsync($ein, $aus, $profil)) ([Windows.Media.Transcoding.PrepareTranscodeResult])
if (-not $plan.CanTranscode) { Write-Output "geht nicht: $($plan.FailureReason)"; exit 1 }
$lauf = $mitStand.MakeGenericMethod([double]).Invoke($null, @($plan.TranscodeAsync()))
$lauf.Wait()
Write-Output "$((Get-Item -LiteralPath $Ziel).Length) Bytes"
