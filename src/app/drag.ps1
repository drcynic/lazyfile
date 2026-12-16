# Windows: a small window to drag files out of (Ctrl+G), what ripdrag is on Linux.
# lazyfile runs it with -EncodedCommand; the paths come in LAZYFILE_DRAG, one per line.
# The window opens under the mouse, in lazyfile's colors, the files with their icons;
# it closes once a drop was taken, or with Escape.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$paths = @($env:LAZYFILE_DRAG -split "`n" | Where-Object { $_ })
if (-not $paths) { exit }

function Get-Rgb($r, $g, $b) { [Drawing.Color]::FromArgb($r, $g, $b) }
$base = Get-Rgb 0x1e 0x1e 0x2e
$mantle = Get-Rgb 0x18 0x18 0x25
$surface0 = Get-Rgb 0x31 0x32 0x44
$overlay0 = Get-Rgb 0x6c 0x70 0x86
$text = Get-Rgb 0xcd 0xd6 0xf4
$lavender = Get-Rgb 0xb4 0xbe 0xfe
$peach = Get-Rgb 0xfa 0xb3 0x87

$font = New-Object Drawing.Font('Segoe UI', 10)
$small = New-Object Drawing.Font('Segoe UI', 9)
$rowH = 32; $iconW = 24; $pad = 12; $maxRows = 8
$flags = [Windows.Forms.TextFormatFlags]'VerticalCenter, EndEllipsis, NoPrefix, SingleLine'

# the rows: icon and name; past $maxRows the last row says how many more
$shown = if ($paths.Count -gt $maxRows) { $maxRows - 1 } else { $maxRows }
$rows = @(foreach ($p in ($paths | Select-Object -First $shown)) {
    $dir = [IO.Directory]::Exists($p)
    $icon = $null
    if (-not $dir) { try { $icon = [Drawing.Icon]::ExtractAssociatedIcon($p) } catch {} }
    $name = [IO.Path]::GetFileName($p.TrimEnd('\'))
    if (-not $name) { $name = $p }
    [pscustomobject]@{ Name = $name + $(if ($dir) { '/' } else { '' }); Icon = $icon; Dir = $dir }
})
$more = $paths.Count - $rows.Count
$moreText = "… and $more more"
$hint = 'Drag from here  ·  Esc closes'

# as wide as the longest name (within limits), as high as the rows
$measure = { param($s, $fnt) [Windows.Forms.TextRenderer]::MeasureText($s, $fnt).Width }
$textW = ($rows | ForEach-Object { & $measure $_.Name $font } | Measure-Object -Maximum).Maximum
$w = [int][Math]::Min(560, [Math]::Max(300, $textW + $iconW + 10 + 4 * $pad))
$listH = ($rows.Count + [int]($more -gt 0)) * $rowH + $pad
$list = New-Object Drawing.Rectangle($pad, $pad, ($w - 2 * $pad), $listH)
$h = $list.Bottom + 30

function New-RoundRect($r, $rad) {
    $p = New-Object Drawing.Drawing2D.GraphicsPath
    $d = 2 * $rad
    $p.AddArc($r.X, $r.Y, $d, $d, 180, 90)
    $p.AddArc($r.Right - $d, $r.Y, $d, $d, 270, 90)
    $p.AddArc($r.Right - $d, $r.Bottom - $d, $d, $d, 0, 90)
    $p.AddArc($r.X, $r.Bottom - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    $p
}

$f = New-Object Windows.Forms.Form
$f.Text = if ($paths.Count -eq 1) { 'Drag 1 file' } else { "Drag $($paths.Count) files" }
$f.ShowIcon = $false
$f.FormBorderStyle = 'FixedSingle'
$f.MaximizeBox = $false
$f.MinimizeBox = $false
$f.TopMost = $true
$f.BackColor = $base
$f.ClientSize = New-Object Drawing.Size($w, $h)
$f.Cursor = [Windows.Forms.Cursors]::Hand
$f.KeyPreview = $true
# no flicker when the highlight changes
$f.GetType().GetProperty('DoubleBuffered', [Reflection.BindingFlags]'NonPublic, Instance').SetValue($f, $true)

# under the mouse (it is in the terminal, near where the drag goes), on the screen
$at = [Windows.Forms.Cursor]::Position
$area = [Windows.Forms.Screen]::FromPoint($at).WorkingArea
$f.StartPosition = 'Manual'
$x = [Math]::Max($area.Left, [Math]::Min($at.X - [int]($f.Width / 2), $area.Right - $f.Width))
$y = [Math]::Max($area.Top, [Math]::Min($at.Y - [int]($f.Height / 2), $area.Bottom - $f.Height))
$f.Location = New-Object Drawing.Point($x, $y)

$script:hover = $false
$f.Add_MouseEnter({ $script:hover = $true; $f.Invalidate() })
$f.Add_MouseLeave({ $script:hover = $false; $f.Invalidate() })
$f.Add_KeyDown({ if ($_.KeyCode -eq 'Escape') { $f.Close() } })

$f.Add_Paint({
    $g = $_.Graphics
    $g.SmoothingMode = 'AntiAlias'
    # the files on a card; lit (peach edge) while the mouse is over it
    $card = New-RoundRect $list 8
    $g.FillPath((New-Object Drawing.SolidBrush($(if ($script:hover) { $surface0 } else { $mantle }))), $card)
    if ($script:hover) { $g.DrawPath((New-Object Drawing.Pen($peach, 1.5)), $card) }
    $top = $list.Y + [int]($pad / 2)
    $ix = $list.X + $pad
    $tx = $ix + $iconW + 10
    foreach ($r in $rows) {
        $iy = $top + [int](($rowH - $iconW) / 2)
        if ($r.Icon) {
            $g.DrawIcon($r.Icon, (New-Object Drawing.Rectangle($ix, $iy, $iconW, $iconW)))
        } elseif ($r.Dir) {
            # a folder: tab and body
            $b = New-Object Drawing.SolidBrush($lavender)
            $g.FillPath($b, (New-RoundRect (New-Object Drawing.Rectangle($ix, ($iy + 3), 10, 6)) 2))
            $g.FillPath($b, (New-RoundRect (New-Object Drawing.Rectangle($ix, ($iy + 6), $iconW, ($iconW - 8))) 2))
        } else {
            $g.DrawPath((New-Object Drawing.Pen($overlay0, 1.5)), (New-RoundRect (New-Object Drawing.Rectangle(($ix + 4), $iy, ($iconW - 8), $iconW)) 2))
        }
        $tr = New-Object Drawing.Rectangle($tx, $top, ($list.Right - $tx - $pad), $rowH)
        [Windows.Forms.TextRenderer]::DrawText($g, $r.Name, $font, $tr, $text, $flags)
        $top += $rowH
    }
    if ($more -gt 0) {
        $tr = New-Object Drawing.Rectangle($tx, $top, ($list.Right - $tx - $pad), $rowH)
        [Windows.Forms.TextRenderer]::DrawText($g, $moreText, $font, $tr, $overlay0, $flags)
    }
    $hr = New-Object Drawing.Rectangle(0, $list.Bottom, $w, ($h - $list.Bottom))
    [Windows.Forms.TextRenderer]::DrawText($g, $hint, $small, $hr, $(if ($script:hover) { $peach } else { $overlay0 }), [Windows.Forms.TextFormatFlags]'HorizontalCenter, VerticalCenter, NoPrefix')
})

$f.Add_MouseDown({
    if ($_.Button -ne 'Left') { return }
    $files = New-Object Collections.Specialized.StringCollection
    foreach ($p in $paths) { [void]$files.Add($p) }
    $d = New-Object Windows.Forms.DataObject
    $d.SetFileDropList($files)
    if ($f.DoDragDrop($d, 'Copy') -ne 'None') { $f.Close() }
})
$f.Add_Shown({ $f.Activate() })
[void]$f.ShowDialog()
