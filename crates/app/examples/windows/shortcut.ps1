# Keep a private Start menu entry pointing at the verified release.
$ErrorActionPreference = 'Stop'
$programs = [Environment]::GetFolderPath('Programs')
$path = Join-Path $programs 'Clip Review V2.lnk'
$exe = $env:CLIP_REVIEW_EXE
$directory = Split-Path -Parent $exe
$builds = Split-Path -Parent $directory
$shell = New-Object -ComObject WScript.Shell
if (Test-Path -LiteralPath $path) {
    $item = Get-Item -LiteralPath $path -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked shortcut path' }
    $previous = $shell.CreateShortcut($path)
    $old = $previous.TargetPath
    if ($old -eq $exe) { return }
    $build = Split-Path -Parent $old
    if ((Split-Path -Leaf $old) -ne 'clip-review-v2.exe' -or
        (Split-Path -Leaf $build) -notmatch '^[a-f0-9]{12,64}$' -or
        (Split-Path -Parent $build) -ne $builds -or $previous.Arguments) {
        throw 'An unrelated Start menu entry already exists'
    }
}
$link = $shell.CreateShortcut($path)
$link.TargetPath = $exe
$link.WorkingDirectory = $directory
$link.Description = 'Clip Review V2'
$link.IconLocation = $exe + ',0'
$link.Save()
if ($shell.CreateShortcut($path).TargetPath -ne $exe) { throw 'Unexpected shortcut target' }
