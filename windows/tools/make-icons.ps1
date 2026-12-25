# Generates app icons from the source PNG: white background -> transparent,
# then writes PNGs of several sizes and a multi-size icon.ico (PNG-compressed entries).
param(
    [string]$Source = (Join-Path $PSScriptRoot '..\..\图标\蓝色渐变连接分子图标.png'),
    [string]$OutDir = (Join-Path $PSScriptRoot '..\src-tauri\icons')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class IconTool {
    // Flood-fill from the borders, turning near-white pixels transparent.
    // Edge pixels get partial alpha for smoother anti-aliasing.
    public static Bitmap RemoveWhite(Bitmap src) {
        int w = src.Width, h = src.Height;
        var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bmp)) g.DrawImage(src, 0, 0, w, h);
        var rect = new Rectangle(0, 0, w, h);
        var data = bmp.LockBits(rect, ImageLockMode.ReadWrite, PixelFormat.Format32bppArgb);
        int stride = data.Stride;
        byte[] px = new byte[stride * h];
        Marshal.Copy(data.Scan0, px, 0, px.Length);
        bool[] seen = new bool[w * h];
        var q = new Queue<int>();
        Func<int, int> minc = i => Math.Min(px[i], Math.Min(px[i + 1], px[i + 2]));
        for (int x = 0; x < w; x++) { q.Enqueue(x); q.Enqueue((h - 1) * w + x); }
        for (int y = 0; y < h; y++) { q.Enqueue(y * w); q.Enqueue(y * w + w - 1); }
        while (q.Count > 0) {
            int p = q.Dequeue();
            if (seen[p]) continue;
            seen[p] = true;
            int x = p % w, y = p / w;
            int i = y * stride + x * 4;
            int m = minc(i);
            if (m < 150) continue; // reached the icon body
            // whiteness 150..235 -> partial alpha, >=235 -> fully transparent
            int a = m >= 235 ? 0 : (int)(255 * (235 - m) / 85.0);
            px[i + 3] = (byte)Math.Min(px[i + 3], a);
            if (m < 200) continue; // don't propagate through the soft edge
            if (x > 0) q.Enqueue(p - 1);
            if (x < w - 1) q.Enqueue(p + 1);
            if (y > 0) q.Enqueue(p - w);
            if (y < h - 1) q.Enqueue(p + w);
        }
        Marshal.Copy(px, 0, data.Scan0, px.Length);
        bmp.UnlockBits(data);
        return bmp;
    }

    public static Bitmap Resize(Bitmap src, int size) {
        var bmp = new Bitmap(size, size, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bmp)) {
            g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.HighQuality;
            g.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.HighQuality;
            g.CompositingQuality = System.Drawing.Drawing2D.CompositingQuality.HighQuality;
            g.Clear(Color.Transparent);
            g.DrawImage(src, 0, 0, size, size);
        }
        return bmp;
    }
}
'@

New-Item -ItemType Directory -Force $OutDir | Out-Null
$src = [System.Drawing.Bitmap]::FromFile((Resolve-Path $Source))
$clean = [IconTool]::RemoveWhite($src)

$pngSizes = @{ '32x32.png' = 32; '128x128.png' = 128; '128x128@2x.png' = 256; 'icon.png' = 512; 'tray.png' = 64 }
foreach ($k in $pngSizes.Keys) {
    $b = [IconTool]::Resize($clean, $pngSizes[$k])
    $b.Save((Join-Path $OutDir $k), [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
}

# Multi-size ICO with PNG entries
$icoSizes = 16, 24, 32, 48, 64, 128, 256
$blobs = foreach ($s in $icoSizes) {
    $b = [IconTool]::Resize($clean, $s)
    $ms = New-Object System.IO.MemoryStream
    $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    , $ms.ToArray()
}
$out = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($out)
$bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]$icoSizes.Count)
$offset = 6 + 16 * $icoSizes.Count
for ($i = 0; $i -lt $icoSizes.Count; $i++) {
    $s = $icoSizes[$i]; $len = $blobs[$i].Length
    $dim = if ($s -ge 256) { 0 } else { $s }
    $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([UInt16]1); $bw.Write([UInt16]32); $bw.Write([UInt32]$len); $bw.Write([UInt32]$offset)
    $offset += $len
}
foreach ($blob in $blobs) { $bw.Write($blob) }
$bw.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $OutDir 'icon.ico'), $out.ToArray())
$clean.Dispose(); $src.Dispose()
Write-Host "Icons written to $OutDir"
