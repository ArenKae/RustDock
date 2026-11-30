using System;

public sealed class Pixmap
{
    public readonly int Width;
    public readonly int Height;
    public readonly byte[] Bgra;

    public Pixmap(int width, int height, byte[] bgra)
    {
        Width = width;
        Height = height;
        Bgra = bgra;
    }
}

public static class ImageOps
{
    const int VisibleAlpha = 8;

    public static Pixmap Crop(Pixmap source, int left, int top, int width, int height)
    {
        var data = new byte[width * height * 4];
        for (int y = 0; y < height; y++)
        {
            Buffer.BlockCopy(source.Bgra, ((top + y) * source.Width + left) * 4, data, y * width * 4, width * 4);
        }
        return new Pixmap(width, height, data);
    }

    public static Pixmap TrimTransparent(Pixmap source)
    {
        int left = source.Width, top = source.Height, right = -1, bottom = -1;
        for (int p = 0; p < source.Width * source.Height; p++)
        {
            if (source.Bgra[p * 4 + 3] <= VisibleAlpha)
            {
                continue;
            }
            int x = p % source.Width, y = p / source.Width;
            left = Math.Min(left, x);
            right = Math.Max(right, x);
            top = Math.Min(top, y);
            bottom = Math.Max(bottom, y);
        }
        if (right < 0)
        {
            throw new InvalidOperationException("the image is fully transparent");
        }
        return Crop(source, left, top, right - left + 1, bottom - top + 1);
    }

    // Area-average downscale on premultiplied color, centered on a canvas with a margin that is a
    // fraction of each side.
    public static Pixmap Fit(Pixmap source, int width, int height, double margin)
    {
        double scale = Math.Min(width * (1 - 2 * margin) / source.Width, height * (1 - 2 * margin) / source.Height);
        double offsetX = (width - source.Width * scale) / 2, offsetY = (height - source.Height * scale) / 2;
        double unit = scale * scale;
        var result = new byte[width * height * 4];
        for (int dy = 0; dy < height; dy++)
        {
            double y0 = Math.Max(0, (dy - offsetY) / scale), y1 = Math.Min(source.Height, (dy + 1 - offsetY) / scale);
            if (y1 <= y0)
            {
                continue;
            }
            for (int dx = 0; dx < width; dx++)
            {
                double x0 = Math.Max(0, (dx - offsetX) / scale), x1 = Math.Min(source.Width, (dx + 1 - offsetX) / scale);
                if (x1 <= x0)
                {
                    continue;
                }
                double weight = 0, red = 0, green = 0, blue = 0;
                for (int sy = (int)Math.Floor(y0); sy < Math.Ceiling(y1); sy++)
                {
                    double wy = Math.Min(sy + 1, y1) - Math.Max(sy, y0);
                    for (int sx = (int)Math.Floor(x0); sx < Math.Ceiling(x1); sx++)
                    {
                        double wx = Math.Min(sx + 1, x1) - Math.Max(sx, x0);
                        int i = (sy * source.Width + sx) * 4;
                        double covered = wx * wy * source.Bgra[i + 3] / 255.0;
                        weight += covered;
                        red += covered * source.Bgra[i + 2];
                        green += covered * source.Bgra[i + 1];
                        blue += covered * source.Bgra[i];
                    }
                }
                if (weight <= 0)
                {
                    continue;
                }
                int o = (dy * width + dx) * 4;
                result[o] = (byte)Math.Round(blue / weight);
                result[o + 1] = (byte)Math.Round(green / weight);
                result[o + 2] = (byte)Math.Round(red / weight);
                result[o + 3] = (byte)Math.Round(Math.Min(1, weight * unit) * 255);
            }
        }
        return new Pixmap(width, height, result);
    }

    public static Pixmap LightenInk(Pixmap source, int maxChroma, int red, int green, int blue)
    {
        var data = (byte[])source.Bgra.Clone();
        for (int i = 0; i < data.Length; i += 4)
        {
            int high = Math.Max(data[i], Math.Max(data[i + 1], data[i + 2]));
            int low = Math.Min(data[i], Math.Min(data[i + 1], data[i + 2]));
            if (data[i + 3] > 0 && high - low <= maxChroma)
            {
                data[i] = (byte)blue;
                data[i + 1] = (byte)green;
                data[i + 2] = (byte)red;
            }
        }
        return new Pixmap(source.Width, source.Height, data);
    }

    public static byte[] ToDib(Pixmap source)
    {
        int w = source.Width, h = source.Height;
        int maskRow = (w + 31) / 32 * 4;
        var data = new byte[40 + w * h * 4 + maskRow * h];
        BitConverter.GetBytes(40).CopyTo(data, 0);
        BitConverter.GetBytes(w).CopyTo(data, 4);
        BitConverter.GetBytes(h * 2).CopyTo(data, 8);
        BitConverter.GetBytes((short)1).CopyTo(data, 12);
        BitConverter.GetBytes((short)32).CopyTo(data, 14);
        BitConverter.GetBytes(w * h * 4).CopyTo(data, 20);
        for (int y = 0; y < h; y++)
        {
            Buffer.BlockCopy(source.Bgra, (h - 1 - y) * w * 4, data, 40 + y * w * 4, w * 4);
        }
        return data;
    }
}
