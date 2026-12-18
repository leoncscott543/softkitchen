# Optional Windows artwork generator. Cargo uses the checked-in halo/icon.ico.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using static System.Math;
public static class HaloIcon {
    static double Glow(double d) => Exp(-d*d);
    static double Clamp(double value) => Min(1, Max(0, value));
    static int Byte(double value) => (int)Min(255, Max(0, Round(value)));

    // Draw the light alone. Coverage is premultiplied while sampling the
    // tilted loop, then converted to straight alpha for the PNG frames.
    public static int Pixel(int x, int y, int n) {
        const double major = 0.442, minor = 0.172, angle = 0.34;
        const int samples = 5;
        double r=0, g=0, b=0, a=0;
        for (int i=0; i<samples; ++i) for (int j=0; j<samples; ++j) {
            double u = (x+(i+0.5)/samples)/n-0.5, v = (y+(j+0.5)/samples)/n-0.5;
            double p = (u*Cos(angle)-v*Sin(angle))/major;
            double q = (u*Sin(angle)+v*Cos(angle))/minor;
            double t = Sqrt(p*p+q*q);
            if (t == 0) continue;
            double d = Abs(t-1)*t/Sqrt(p*p/(major*major)+q*q/(minor*minor));
            double near = Clamp(0.5+0.38*q+0.29*p);
            double width = 0.008+0.009*near+0.45/n;
            double core = Glow(d/width);
            double light = Clamp(1.55*core+0.55*Glow(d/(width*1.7))+0.19*Glow(d/0.043));
            double heat = (0.4+0.6*near)*core;
            r += light*255;
            g += light*(106+55*near+91*heat);
            b += light*(16+31*near+155*heat);
            a += light;
        }
        int alpha = Byte(a*255/(samples*samples));
        return alpha==0 ? 0 : alpha<<24 | Byte(r/a)<<16 | Byte(g/a)<<8 | Byte(b/a);
    }
}
'@

$sizes = 16, 20, 24, 32, 40, 48, 64, 96, 128, 256
$stream = [IO.MemoryStream]::new()
$ico = [IO.BinaryWriter]::new($stream)
$ico.Write([uint16]0)
$ico.Write([uint16]1)
$ico.Write([uint16]$sizes.Length)
$offset = 6 + 16 * $sizes.Length
foreach ($n in $sizes) {
    $frame = [Drawing.Bitmap]::new($n,$n)
    for ($y=0; $y -lt $n; ++$y) {
        for ($x=0; $x -lt $n; ++$x) {
            $frame.SetPixel($x,$y,[Drawing.Color]::FromArgb([HaloIcon]::Pixel($x,$y,$n)))
        }
    }
    $stream.Position = $offset
    $frame.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
    $frame.Dispose()
    $size = $stream.Length - $offset
    $stream.Position = 6 + 16 * $sizes.IndexOf($n)
    $ico.Write([byte[]]@(($n % 256), ($n % 256), 0, 0, 1, 0, 32, 0))
    $ico.Write([uint32]$size)
    $ico.Write([uint32]$offset)
    $offset += $size
}
[IO.File]::WriteAllBytes((Join-Path $PSScriptRoot '../halo/icon.ico'),$stream.ToArray())
$ico.Dispose()
