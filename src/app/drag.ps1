# Windows: a small window to drag files out of (Ctrl+G), what ripdrag is on Linux.
# lazyfile runs it with -EncodedCommand; the paths come in LAZYFILE_DRAG, one per line.
# The window closes once a drop was taken, or with Escape.
Add-Type -AssemblyName System.Windows.Forms
$paths = @($env:LAZYFILE_DRAG -split "`n" | Where-Object { $_ })
if (-not $paths) { exit }
$f = New-Object Windows.Forms.Form
$f.Text = if ($paths.Count -eq 1) { 'Drag 1 file' } else { "Drag $($paths.Count) files" }
$f.TopMost = $true
$f.StartPosition = 'CenterScreen'
$f.Size = '360,160'
$f.KeyPreview = $true
$f.Add_KeyDown({ if ($_.KeyCode -eq 'Escape') { $f.Close() } })
$l = New-Object Windows.Forms.Label
$l.Dock = 'Fill'
$l.TextAlign = 'MiddleCenter'
$names = $paths | ForEach-Object { Split-Path $_ -Leaf }
$l.Text = if ($names.Count -gt 6) { (($names | Select-Object -First 5) -join "`n") + "`n… and $($names.Count - 5) more" } else { $names -join "`n" }
$l.Add_MouseDown({
    $files = New-Object Collections.Specialized.StringCollection
    $paths | ForEach-Object { [void]$files.Add($_) }
    $d = New-Object Windows.Forms.DataObject
    $d.SetFileDropList($files)
    if ($l.DoDragDrop($d, 'Copy') -ne 'None') { $f.Close() }
})
$f.Controls.Add($l)
$f.Add_Shown({ $f.Activate() })
[void]$f.ShowDialog()
