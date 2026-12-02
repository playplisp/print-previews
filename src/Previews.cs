// P'lisp Model Previews: a small Windows browser for .3mf, .stl and .obj files.
// Shows a large rendered preview of every model in a folder. Click a tile to open it in your slicer.
// Build: build.cmd (uses the .NET Framework 4.x csc.exe that ships with Windows).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Threading.Tasks;
using System.Windows.Forms;
using System.Xml;

[assembly: System.Reflection.AssemblyTitle("P'lisp Model Previews")]
[assembly: System.Reflection.AssemblyProduct("P'lisp Model Previews")]
[assembly: System.Reflection.AssemblyDescription("Big rendered previews of 3MF, STL and OBJ files")]
[assembly: System.Reflection.AssemblyCopyright("Copyright (c) 2026 p'lisp. MIT License.")]
[assembly: System.Reflection.AssemblyVersion("0.1.0.0")]
[assembly: System.Reflection.AssemblyFileVersion("0.1.0.0")]

namespace ThreeMfPreviews
{
    static class Program
    {
        [DllImport("user32.dll")] static extern bool SetProcessDPIAware();

        [STAThread]
        static void Main(string[] args)
        {
            try { SetProcessDPIAware(); } catch { }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            if (args.Length >= 3 && args[0] == "--render")
            {
                // Headless test: --render <model> <out.png>
                RenderResult r = Renderer.RenderFile(args[1]);
                if (r.Image != null) r.Image.Save(args[2], ImageFormat.Png);
                Console.WriteLine(r.Info ?? r.Error);
                return;
            }
            if (args.Length >= 3 && args[0] == "--icon")
            {
                // Build tool: --icon <model> <out.ico> [out.png] renders the model and writes a multi-size icon.
                IconMaker.Make(args[1], args[2], args.Length >= 4 ? args[3] : null);
                return;
            }
            if (args.Length >= 3 && args[0] == "--shot")
            {
                // Self-test: --shot <folder> <out.png> — open the window, wait for previews, save a screenshot, exit.
                MainForm sf = new MainForm(args[1]);
                sf.ShotPath = args[2]; if (args.Length >= 4) sf.ShotDelay = int.Parse(args[3]);
                if (args.Length >= 5) sf.ShotSetup(int.Parse(args[4]), args.Length >= 6 ? args[5] : "", args.Length >= 7 && args[6] == "sub");
                Application.Run(sf);
                return;
            }
            Application.Run(new MainForm(args.Length > 0 ? args[0] : null));
        }
    }

    // ------------------------------------------------------------------ mesh loading

    class Mesh
    {
        public List<float> V = new List<float>();   // x,y,z per triangle corner (9 floats per triangle)
        public List<byte> Part = new List<byte>();  // part index per triangle (for colour)
        public string Unit = "mm";
    }

    static class MeshLoader
    {
        public static Mesh Load(string path)
        {
            string ext = Path.GetExtension(path).ToLowerInvariant();
            if (ext == ".stl") return LoadStl(path);
            if (ext == ".obj") return LoadObj(path);
            return Load3mf(path);
        }

        // ---- STL
        static Mesh LoadStl(string path)
        {
            Mesh m = new Mesh();
            byte[] data = File.ReadAllBytes(path);
            bool binary = true;
            if (data.Length >= 84)
            {
                uint n = BitConverter.ToUInt32(data, 80);
                if (84 + (long)n * 50 != data.Length) binary = false;
            }
            else binary = false;
            if (binary)
            {
                uint n = BitConverter.ToUInt32(data, 80);
                for (int i = 0; i < n; i++)
                {
                    int o = 84 + i * 50 + 12;
                    for (int k = 0; k < 9; k++) m.V.Add(BitConverter.ToSingle(data, o + k * 4));
                    m.Part.Add(0);
                }
            }
            else
            {
                string text = Encoding.ASCII.GetString(data);
                int count = 0;
                foreach (string raw in text.Split('\n'))
                {
                    string line = raw.Trim();
                    if (!line.StartsWith("vertex")) continue;
                    string[] p = line.Split(new char[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                    if (p.Length < 4) continue;
                    m.V.Add(F(p[1])); m.V.Add(F(p[2])); m.V.Add(F(p[3]));
                    if (++count % 3 == 0) m.Part.Add(0);
                }
            }
            return m;
        }

        static float F(string s) { return float.Parse(s, NumberStyles.Float, CultureInfo.InvariantCulture); }

        // ---- OBJ: "v x y z" and "f a b c ..." (a may be a, a/t, a//n or a/t/n; negative = from the end). Axes as-is, like slicers do.
        static Mesh LoadObj(string path)
        {
            Mesh m = new Mesh();
            List<float> v = new List<float>();
            char[] ws = { ' ', '\t' };
            foreach (string raw in File.ReadLines(path))
            {
                string line = raw.Trim();
                if (line.StartsWith("v "))
                {
                    string[] p = line.Split(ws, StringSplitOptions.RemoveEmptyEntries);
                    if (p.Length >= 4) { v.Add(F(p[1])); v.Add(F(p[2])); v.Add(F(p[3])); }
                }
                else if (line.StartsWith("f "))
                {
                    string[] p = line.Split(ws, StringSplitOptions.RemoveEmptyEntries);
                    int count = v.Count / 3;
                    List<int> idx = new List<int>();
                    for (int i = 1; i < p.Length; i++)
                    {
                        int slash = p[i].IndexOf('/');
                        int k = int.Parse(slash >= 0 ? p[i].Substring(0, slash) : p[i], CultureInfo.InvariantCulture);
                        k = k < 0 ? count + k : k - 1;
                        if (k >= 0 && k < count) idx.Add(k);
                    }
                    for (int i = 1; i + 1 < idx.Count; i++)  // fan
                    {
                        foreach (int k in new int[] { idx[0], idx[i], idx[i + 1] }) { m.V.Add(v[k * 3]); m.V.Add(v[k * 3 + 1]); m.V.Add(v[k * 3 + 2]); }
                        m.Part.Add(0);
                    }
                }
            }
            return m;
        }

        // ---- 3MF
        class Comp { public string File; public string Obj; public double[] T; }
        class ObjDef { public List<float> Verts = new List<float>(); public List<int> Tris = new List<int>(); public List<Comp> Comps = new List<Comp>(); }
        class ModelFile { public Dictionary<string, ObjDef> Objects = new Dictionary<string, ObjDef>(); public List<Comp> Build = new List<Comp>(); public string Unit = "millimeter"; }

        static Mesh Load3mf(string path)
        {
            Dictionary<string, ModelFile> files = new Dictionary<string, ModelFile>(StringComparer.OrdinalIgnoreCase);
            using (ZipArchive zip = ZipFile.OpenRead(path))
            {
                foreach (ZipArchiveEntry e in zip.Entries)
                {
                    if (!e.FullName.EndsWith(".model", StringComparison.OrdinalIgnoreCase)) continue;
                    using (Stream s = e.Open()) files["/" + e.FullName.TrimStart('/')] = ParseModel(s);
                }
            }
            Mesh mesh = new Mesh();
            string root = "/3D/3dmodel.model";
            if (!files.ContainsKey(root)) root = files.Keys.FirstOrDefault();
            if (root == null) return mesh;
            ModelFile rf = files[root];
            mesh.Unit = UnitShort(rf.Unit);
            int part = 0;
            if (rf.Build.Count > 0)
            {
                foreach (Comp item in rf.Build)
                {
                    Emit(files, item.File ?? root, item.Obj, item.T ?? Identity(), mesh, (byte)(part % 250), 0);
                    part++;
                }
            }
            else
            {
                foreach (KeyValuePair<string, ModelFile> f in files)
                    foreach (string id in f.Value.Objects.Keys) { Emit(files, f.Key, id, Identity(), mesh, (byte)(part % 250), 0); part++; }
            }
            return mesh;
        }

        static string UnitShort(string u)
        {
            switch ((u ?? "").ToLowerInvariant())
            {
                case "micron": return "µm";
                case "centimeter": return "cm";
                case "inch": return "in";
                case "foot": return "ft";
                case "meter": return "m";
                default: return "mm";
            }
        }

        static double[] Identity() { return new double[] { 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0 }; }

        static double[] ParseT(string s)
        {
            if (string.IsNullOrEmpty(s)) return null;
            string[] p = s.Split(new char[] { ' ', '\t', '\n', '\r' }, StringSplitOptions.RemoveEmptyEntries);
            if (p.Length != 12) return null;
            double[] t = new double[12];
            for (int i = 0; i < 12; i++) t[i] = double.Parse(p[i], NumberStyles.Float, CultureInfo.InvariantCulture);
            return t;
        }

        // a then b: point * A * B
        static double[] Mul(double[] a, double[] b)
        {
            double[] r = new double[12];
            for (int row = 0; row < 4; row++)
            {
                double x = a[row * 3], y = a[row * 3 + 1], z = a[row * 3 + 2];
                for (int c = 0; c < 3; c++)
                {
                    double v = x * b[c] + y * b[3 + c] + z * b[6 + c];
                    if (row == 3) v += b[9 + c];
                    r[row * 3 + c] = v;
                }
            }
            return r;
        }

        static void Emit(Dictionary<string, ModelFile> files, string file, string id, double[] t, Mesh mesh, byte part, int depth)
        {
            if (depth > 16 || id == null) return;
            ModelFile mf;
            if (!files.TryGetValue(file, out mf)) return;
            ObjDef o;
            if (!mf.Objects.TryGetValue(id, out o)) return;
            List<float> v = o.Verts;
            for (int i = 0; i + 2 < o.Tris.Count; i += 3)
            {
                for (int k = 0; k < 3; k++)
                {
                    int vi = o.Tris[i + k] * 3;
                    if (vi + 2 >= v.Count) { vi = 0; }
                    double x = v[vi], y = v[vi + 1], z = v[vi + 2];
                    mesh.V.Add((float)(x * t[0] + y * t[3] + z * t[6] + t[9]));
                    mesh.V.Add((float)(x * t[1] + y * t[4] + z * t[7] + t[10]));
                    mesh.V.Add((float)(x * t[2] + y * t[5] + z * t[8] + t[11]));
                }
                mesh.Part.Add(part);
            }
            foreach (Comp c in o.Comps)
                Emit(files, c.File ?? file, c.Obj, Mul(c.T ?? Identity(), t), mesh, part, depth + 1);
        }

        static ModelFile ParseModel(Stream s)
        {
            ModelFile mf = new ModelFile();
            XmlReaderSettings xs = new XmlReaderSettings();
            xs.IgnoreComments = true; xs.IgnoreWhitespace = true; xs.DtdProcessing = DtdProcessing.Ignore;
            ObjDef cur = null;
            bool inBuild = false;
            using (XmlReader r = XmlReader.Create(s, xs))
            {
                while (r.Read())
                {
                    if (r.NodeType == XmlNodeType.EndElement)
                    {
                        if (r.LocalName == "object") cur = null;
                        else if (r.LocalName == "build") inBuild = false;
                        continue;
                    }
                    if (r.NodeType != XmlNodeType.Element) continue;
                    switch (r.LocalName)
                    {
                        case "model":
                            string u = r.GetAttribute("unit"); if (u != null) mf.Unit = u; break;
                        case "object":
                            cur = new ObjDef(); mf.Objects[r.GetAttribute("id") ?? ""] = cur;
                            if (r.IsEmptyElement) cur = null;
                            break;
                        case "vertex":
                            if (cur != null)
                            {
                                cur.Verts.Add(F(r.GetAttribute("x"))); cur.Verts.Add(F(r.GetAttribute("y"))); cur.Verts.Add(F(r.GetAttribute("z")));
                            }
                            break;
                        case "triangle":
                            if (cur != null)
                            {
                                cur.Tris.Add(int.Parse(r.GetAttribute("v1"), CultureInfo.InvariantCulture));
                                cur.Tris.Add(int.Parse(r.GetAttribute("v2"), CultureInfo.InvariantCulture));
                                cur.Tris.Add(int.Parse(r.GetAttribute("v3"), CultureInfo.InvariantCulture));
                            }
                            break;
                        case "component":
                            if (cur != null) cur.Comps.Add(ReadComp(r));
                            break;
                        case "build": inBuild = !r.IsEmptyElement; break;
                        case "item":
                            if (inBuild) mf.Build.Add(ReadComp(r));
                            break;
                    }
                }
            }
            return mf;
        }

        static Comp ReadComp(XmlReader r)
        {
            Comp c = new Comp();
            c.Obj = r.GetAttribute("objectid");
            c.T = ParseT(r.GetAttribute("transform"));
            if (r.MoveToFirstAttribute())
            {
                do { if (r.LocalName == "path") c.File = "/" + r.Value.TrimStart('/'); } while (r.MoveToNextAttribute());
                r.MoveToElement();
            }
            return c;
        }

        public static Bitmap EmbeddedThumbnail(string path)
        {
            if (!path.EndsWith(".3mf", StringComparison.OrdinalIgnoreCase)) return null;
            try
            {
                using (ZipArchive zip = ZipFile.OpenRead(path))
                {
                    ZipArchiveEntry best = null;
                    foreach (ZipArchiveEntry e in zip.Entries)
                    {
                        string n = e.FullName.ToLowerInvariant();
                        if (!n.StartsWith("metadata/") || !n.EndsWith(".png")) continue;
                        if (best == null || e.Length > best.Length) best = e;
                    }
                    if (best == null) return null;
                    using (Stream s = best.Open())
                    using (MemoryStream ms = new MemoryStream())
                    {
                        s.CopyTo(ms); ms.Position = 0;
                        using (Bitmap b = new Bitmap(ms)) return new Bitmap(b);
                    }
                }
            }
            catch { return null; }
        }
    }

    // ------------------------------------------------------------------ software renderer

    class RenderResult { public Bitmap Image; public string Info; public string Error; }

    static class Renderer
    {
        public const int OutSize = 640;  // cached preview size
        const int SS = 2;                // supersampling factor
        public const int Version = 3;    // bump to invalidate the cache

        static readonly Color[] Palette = {
            Color.FromArgb(236, 112, 40), Color.FromArgb(46, 150, 170), Color.FromArgb(132, 98, 196),
            Color.FromArgb(92, 164, 72), Color.FromArgb(214, 72, 96), Color.FromArgb(200, 166, 46),
            Color.FromArgb(70, 110, 200), Color.FromArgb(150, 120, 90) };

        public static RenderResult RenderFile(string path)
        {
            RenderResult res = new RenderResult();
            Mesh m;
            try { m = MeshLoader.Load(path); }
            catch (Exception ex) { res.Error = ex.Message; m = null; }
            if (m == null || m.Part.Count == 0)
            {
                res.Image = MeshLoader.EmbeddedThumbnail(path);
                if (res.Error == null) res.Error = "no mesh";
                return res;
            }
            res.Image = Render(m, out res.Info);
            return res;
        }

        public static Bitmap Render(Mesh m, out string info) { return Render(m, out info, -35, 28); }

        public static Bitmap Render(Mesh m, out string info, double yawDeg, double elDeg) { return Render(m, out info, yawDeg, elDeg, Palette); }

        public static Bitmap Render(Mesh m, out string info, double yawDeg, double elDeg, Color[] pal)
        {
            int n = m.Part.Count;
            float[] V = m.V.ToArray();
            // world bounds (for the size label)
            float minX = float.MaxValue, minY = float.MaxValue, minZ = float.MaxValue, maxX = float.MinValue, maxY = float.MinValue, maxZ = float.MinValue;
            for (int i = 0; i < V.Length; i += 3)
            {
                float x = V[i], y = V[i + 1], z = V[i + 2];
                if (x < minX) minX = x; if (x > maxX) maxX = x;
                if (y < minY) minY = y; if (y > maxY) maxY = y;
                if (z < minZ) minZ = z; if (z > maxZ) maxZ = z;
            }
            info = string.Format(CultureInfo.InvariantCulture, "{0:0.#} × {1:0.#} × {2:0.#} {3} · {4:N0} tris",
                maxX - minX, maxY - minY, maxZ - minZ, m.Unit, n);

            // view: yaw around Z, then look from the front (-Y) and above
            double yaw = yawDeg * Math.PI / 180, el = elDeg * Math.PI / 180;
            double cy = Math.Cos(yaw), sy = Math.Sin(yaw), ce = Math.Cos(el), se = Math.Sin(el);
            float cx0 = (minX + maxX) / 2, cy0 = (minY + maxY) / 2, cz0 = (minZ + maxZ) / 2;
            float[] P = new float[V.Length]; // screen x, screen y(up), depth(toward camera)
            float pminX = float.MaxValue, pminY = float.MaxValue, pmaxX = float.MinValue, pmaxY = float.MinValue, dmin = float.MaxValue, dmax = float.MinValue;
            for (int i = 0; i < V.Length; i += 3)
            {
                double x = V[i] - cx0, y = V[i + 1] - cy0, z = V[i + 2] - cz0;
                double rx = x * cy - y * sy, ry = x * sy + y * cy;
                float px = (float)rx, py = (float)(se * ry + ce * z), pd = (float)(-ce * ry + se * z);
                P[i] = px; P[i + 1] = py; P[i + 2] = pd;
                if (px < pminX) pminX = px; if (px > pmaxX) pmaxX = px;
                if (py < pminY) pminY = py; if (py > pmaxY) pmaxY = py;
                if (pd < dmin) dmin = pd; if (pd > dmax) dmax = pd;
            }
            int S = OutSize * SS;
            float extent = Math.Max(pmaxX - pminX, pmaxY - pminY);
            if (extent <= 0) extent = 1;
            float scale = S * 0.88f / extent;
            float ox = S / 2f - (pminX + pmaxX) / 2 * scale, oy = S / 2f + (pminY + pmaxY) / 2 * scale;
            for (int i = 0; i < P.Length; i += 3) { P[i] = P[i] * scale + ox; P[i + 1] = oy - P[i + 1] * scale; }

            float[] zb = new float[S * S];
            int[] col = new int[S * S];
            for (int i = 0; i < zb.Length; i++) zb[i] = float.NegativeInfinity;

            // light in view space: x right, y up, z toward camera
            double lx = -0.45, ly = 0.55, lz = 0.70; double ll = Math.Sqrt(lx * lx + ly * ly + lz * lz); lx /= ll; ly /= ll; lz /= ll;
            for (int t = 0; t < n; t++)
            {
                int b = t * 9;
                float x0 = P[b], y0 = P[b + 1], z0 = P[b + 2], x1 = P[b + 3], y1 = P[b + 4], z1 = P[b + 5], x2 = P[b + 6], y2 = P[b + 7], z2 = P[b + 8];
                // normal in view space (screen y is flipped, so use unflipped values via scale)
                double ax = x1 - x0, ay = -(y1 - y0), az = (z1 - z0) * scale, bx = x2 - x0, by = -(y2 - y0), bz = (z2 - z0) * scale;
                double nx = ay * bz - az * by, ny = az * bx - ax * bz, nz = ax * by - ay * bx;
                double nl = Math.Sqrt(nx * nx + ny * ny + nz * nz);
                if (nl < 1e-12) continue;
                nx /= nl; ny /= nl; nz /= nl;
                if (nz < 0) { nx = -nx; ny = -ny; nz = -nz; }
                double diff = Math.Max(0, nx * lx + ny * ly + nz * lz);
                double shade = 0.30 + 0.58 * diff + 0.14 * nz;
                Color pc = pal[m.Part[t] % pal.Length];
                int cr = Clamp((int)(pc.R * shade)), cg = Clamp((int)(pc.G * shade)), cb = Clamp((int)(pc.B * shade));
                int argb = (255 << 24) | (cr << 16) | (cg << 8) | cb;

                float area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
                if (Math.Abs(area) < 1e-9f) continue;
                float inv = 1f / area;
                int bx0 = Math.Max(0, (int)Math.Floor(Math.Min(x0, Math.Min(x1, x2))));
                int bx1 = Math.Min(S - 1, (int)Math.Ceiling(Math.Max(x0, Math.Max(x1, x2))));
                int by0 = Math.Max(0, (int)Math.Floor(Math.Min(y0, Math.Min(y1, y2))));
                int by1 = Math.Min(S - 1, (int)Math.Ceiling(Math.Max(y0, Math.Max(y1, y2))));
                for (int py = by0; py <= by1; py++)
                {
                    float fy = py + 0.5f;
                    int row = py * S;
                    for (int px = bx0; px <= bx1; px++)
                    {
                        float fx = px + 0.5f;
                        float w0 = ((x2 - x1) * (fy - y1) - (y2 - y1) * (fx - x1)) * inv;
                        float w1 = ((x0 - x2) * (fy - y2) - (y0 - y2) * (fx - x2)) * inv;
                        float w2 = 1 - w0 - w1;
                        if (w0 < 0 || w1 < 0 || w2 < 0) continue;
                        float z = w0 * z0 + w1 * z1 + w2 * z2;
                        int idx = row + px;
                        if (z > zb[idx]) { zb[idx] = z; col[idx] = argb; }
                    }
                }
            }

            // outlines: silhouette and depth jumps
            float th = (dmax - dmin) * 0.02f + 1e-6f;
            int line = (255 << 24) | (52 << 16) | (44 << 8) | 40;
            int[] outc = (int[])col.Clone();
            for (int y = 1; y < S - 1; y++)
                for (int x = 1; x < S - 1; x++)
                {
                    int i = y * S + x;
                    if (col[i] == 0) continue;
                    float z = zb[i];
                    if (col[i - 1] == 0 || col[i + 1] == 0 || col[i - S] == 0 || col[i + S] == 0 ||
                        z - zb[i - 1] > th || z - zb[i + 1] > th || z - zb[i - S] > th || z - zb[i + S] > th)
                        outc[i] = line;
                }

            // downsample with premultiplied alpha
            Bitmap bmp = new Bitmap(OutSize, OutSize, PixelFormat.Format32bppArgb);
            BitmapData bd = bmp.LockBits(new Rectangle(0, 0, OutSize, OutSize), ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
            int[] outPx = new int[OutSize * OutSize];
            for (int y = 0; y < OutSize; y++)
                for (int x = 0; x < OutSize; x++)
                {
                    int a = 0, r = 0, g = 0, bl = 0;
                    for (int dy = 0; dy < SS; dy++)
                        for (int dx = 0; dx < SS; dx++)
                        {
                            int c = outc[(y * SS + dy) * S + x * SS + dx];
                            if (c == 0) continue;
                            a += 255; r += (c >> 16) & 255; g += (c >> 8) & 255; bl += c & 255;
                        }
                    if (a == 0) continue;
                    int cnt = a / 255;
                    int alpha = a / (SS * SS);
                    outPx[y * OutSize + x] = (alpha << 24) | ((r / cnt) << 16) | ((g / cnt) << 8) | (bl / cnt);
                }
            Marshal.Copy(outPx, 0, bd.Scan0, outPx.Length);
            bmp.UnlockBits(bd);
            return bmp;
        }

        static int Clamp(int v) { return v < 0 ? 0 : v > 255 ? 255 : v; }
    }

    // ------------------------------------------------------------------ icon builder

    static class IconMaker
    {
        public static void Make(string model, string icoPath, string pngPath)
        {
            // Stand the model up: turn it 90° about X so its top face looks at the viewer, then view it
            // nearly head-on with a slight turn. A flat object reads better as an icon this way.
            Mesh m = MeshLoader.Load(model);
            if (m.Part.Count == 0) throw new Exception("no mesh in " + model);
            ColourCalculator(m);
            for (int i = 0; i < m.V.Count; i += 3) { float y = m.V[i + 1], z = m.V[i + 2]; m.V[i + 1] = -z; m.V[i + 2] = y; }
            string info;
            Bitmap src = Crop(Renderer.Render(m, out info, -22, 10, IconPalette));
            if (pngPath != null) src.Save(pngPath, ImageFormat.Png);
            int[] sizes = { 256, 128, 64, 48, 32, 24, 16 };
            List<byte[]> pngs = new List<byte[]>();
            foreach (int s in sizes)
            {
                using (Bitmap b = new Bitmap(s, s, PixelFormat.Format32bppArgb))
                using (Graphics g = Graphics.FromImage(b))
                using (MemoryStream ms = new MemoryStream())
                {
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                    g.DrawImage(src, 0, 0, s, s);
                    b.Save(ms, ImageFormat.Png);
                    pngs.Add(ms.ToArray());
                }
            }
            using (BinaryWriter w = new BinaryWriter(File.Create(icoPath)))
            {
                w.Write((short)0); w.Write((short)1); w.Write((short)sizes.Length);
                int offset = 6 + 16 * sizes.Length;
                for (int i = 0; i < sizes.Length; i++)
                {
                    w.Write((byte)(sizes[i] >= 256 ? 0 : sizes[i])); w.Write((byte)(sizes[i] >= 256 ? 0 : sizes[i]));
                    w.Write((byte)0); w.Write((byte)0); w.Write((short)1); w.Write((short)32);
                    w.Write(pngs[i].Length); w.Write(offset);
                    offset += pngs[i].Length;
                }
                foreach (byte[] p in pngs) w.Write(p);
            }
        }

        // p'lisp colours: violet body, dark keys, hot-pink "=" key
        static readonly Color[] IconPalette = { Color.FromArgb(92, 52, 190), Color.FromArgb(52, 46, 104), Color.FromArgb(255, 79, 216), Color.FromArgb(222, 224, 218) };

        // Lying flat, the face is the most common up-facing height and the keys stand above it.
        // Part 0 = body, 1 = key, 2 = the bottom-right key ("=").
        static void ColourCalculator(Mesh m)
        {
            int n = m.Part.Count;
            Dictionary<int, double> area = new Dictionary<int, double>();
            float zmax = float.MinValue;
            for (int t = 0; t < n; t++)
            {
                int b = t * 9;
                double ux = m.V[b + 3] - m.V[b], uy = m.V[b + 4] - m.V[b + 1], vx = m.V[b + 6] - m.V[b], vy = m.V[b + 7] - m.V[b + 1];
                double nz = ux * vy - uy * vx;
                float cz = (m.V[b + 2] + m.V[b + 5] + m.V[b + 8]) / 3;
                if (cz > zmax) zmax = cz;
                if (nz <= 0) continue;
                int key = (int)Math.Round(cz * 10);
                double a; area.TryGetValue(key, out a); area[key] = a + nz;
            }
            float face = area.OrderByDescending(kv => kv.Value).First().Key / 10f;
            if (zmax - face < 0.3f) return;  // no keys standing on the face
            float kx0 = float.MaxValue, kx1 = float.MinValue, ky0 = float.MaxValue;
            bool[] isKey = new bool[n];
            for (int t = 0; t < n; t++)
            {
                int b = t * 9;
                if (Math.Min(m.V[b + 2], Math.Min(m.V[b + 5], m.V[b + 8])) < face + 0.05f) continue;
                isKey[t] = true;
                for (int k = 0; k < 3; k++) { float x = m.V[b + k * 3], y = m.V[b + k * 3 + 1]; kx0 = Math.Min(kx0, x); kx1 = Math.Max(kx1, x); ky0 = Math.Min(ky0, y); }
            }
            float col = (kx1 - kx0) / 5;  // five key columns
            for (int t = 0; t < n; t++)
            {
                if (!isKey[t]) { m.Part[t] = 0; continue; }
                int b = t * 9;
                float cx = (m.V[b] + m.V[b + 3] + m.V[b + 6]) / 3, cy = (m.V[b + 1] + m.V[b + 4] + m.V[b + 7]) / 3;
                m.Part[t] = (byte)(cx > kx1 - col * 0.9f && cy < ky0 + col * 0.85f ? 2 : 1);
            }
            // paint a screen above the keys: a dark bezel and a pale panel, just proud of the face
            float ky1 = float.MinValue, ymax = float.MinValue;
            for (int t = 0; t < n; t++)
                for (int k = 0; k < 3; k++) { float y = m.V[t * 9 + k * 3 + 1]; ymax = Math.Max(ymax, y); if (isKey[t]) ky1 = Math.Max(ky1, y); }
            float top = ymax - col * 0.35f, bottom = ky1 + col * 0.35f;
            if (top - bottom < col) return;
            Quad(m, kx0, bottom, kx1, top, face + 0.05f, 1);
            float bez = col * 0.12f;
            Quad(m, kx0 + bez, bottom + bez, kx1 - bez, top - bez, face + 0.1f, 3);
        }

        static void Quad(Mesh m, float x0, float y0, float x1, float y1, float z, byte part)
        {
            float[] q = { x0, y0, z, x1, y0, z, x1, y1, z, x0, y0, z, x1, y1, z, x0, y1, z };
            m.V.AddRange(q);
            m.Part.Add(part); m.Part.Add(part);
        }

        // crop to the drawn pixels, square, with a small margin
        static Bitmap Crop(Bitmap b)
        {
            int minX = b.Width, minY = b.Height, maxX = -1, maxY = -1;
            for (int y = 0; y < b.Height; y++)
                for (int x = 0; x < b.Width; x++)
                    if (b.GetPixel(x, y).A > 8) { if (x < minX) minX = x; if (x > maxX) maxX = x; if (y < minY) minY = y; if (y > maxY) maxY = y; }
            if (maxX < 0) return b;
            int side = Math.Max(maxX - minX, maxY - minY) + 1;
            int margin = side / 32;
            side += margin * 2;
            int cx = (minX + maxX) / 2, cy = (minY + maxY) / 2;
            Bitmap o = new Bitmap(side, side, PixelFormat.Format32bppArgb);
            using (Graphics g = Graphics.FromImage(o)) g.DrawImage(b, side / 2 - cx, side / 2 - cy, b.Width, b.Height);
            return o;
        }
    }

    // ------------------------------------------------------------------ cache

    static class Cache
    {
        public static readonly string Dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "print-previews", "cache");

        static string Key(string path)
        {
            FileInfo fi = new FileInfo(path);
            string k = path.ToLowerInvariant() + "|" + fi.Length + "|" + fi.LastWriteTimeUtc.Ticks + "|" + Renderer.Version;
            using (SHA1 sha = SHA1.Create())
            {
                byte[] h = sha.ComputeHash(Encoding.UTF8.GetBytes(k));
                return BitConverter.ToString(h).Replace("-", "").Substring(0, 24);
            }
        }

        public static RenderResult Get(string path)
        {
            string key = Key(path);
            string png = Path.Combine(Dir, key + ".png"), txt = Path.Combine(Dir, key + ".txt");
            if (File.Exists(txt))
            {
                RenderResult c = new RenderResult();
                c.Info = File.ReadAllText(txt);
                if (File.Exists(png))
                {
                    using (FileStream fs = File.OpenRead(png))
                    using (Bitmap b = new Bitmap(fs)) c.Image = new Bitmap(b);
                }
                return c;
            }
            RenderResult r = Renderer.RenderFile(path);
            try
            {
                Directory.CreateDirectory(Dir);
                if (r.Image != null) r.Image.Save(png, ImageFormat.Png);
                File.WriteAllText(txt, r.Info ?? "");
            }
            catch { }
            return r;
        }

        public static void Forget(string path)
        {
            string key = Key(path);
            try { File.Delete(Path.Combine(Dir, key + ".png")); File.Delete(Path.Combine(Dir, key + ".txt")); } catch { }
        }
    }

    // ------------------------------------------------------------------ UI

    class Tile : Control
    {
        public string FullPath;
        public bool IsFolder;
        public string Title;
        public string Info = "";
        public string DateText = "";
        public DateTime Modified;
        public long Length;
        public Bitmap Image;
        public bool Pending = true, Busy, Match = true;
        Bitmap scaled;
        int scaledFor;
        bool hover;
        public int ImgSize;
        public float Dpi = 1;

        public Tile()
        {
            SetStyle(ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.UserPaint | ControlStyles.ResizeRedraw, true);
            Cursor = Cursors.Hand;
        }

        public void SetImage(Bitmap b) { if (scaled != null) { scaled.Dispose(); scaled = null; } Image = b; Invalidate(); }

        public void ApplySize(int img)
        {
            ImgSize = img;
            int pad = (int)(8 * Dpi);
            if (IsFolder) Size = new Size(img + pad * 2, (int)(58 * Dpi));
            else Size = new Size(img + pad * 2, img + pad * 2 + (int)(52 * Dpi));
        }

        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; Invalidate(); base.OnMouseLeave(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.ClearTypeGridFit;
            int pad = (int)(8 * Dpi);
            Rectangle card = new Rectangle(0, 0, Width - 1, Height - 1);
            using (GraphicsPath gp = Round(card, (int)(8 * Dpi)))
            {
                using (SolidBrush br = new SolidBrush(hover ? Color.FromArgb(229, 241, 251) : Color.White)) g.FillPath(br, gp);
                using (Pen p = new Pen(hover ? Color.FromArgb(0, 120, 215) : Color.FromArgb(222, 222, 222))) g.DrawPath(p, gp);
            }
            Font f = Parent != null ? Parent.Font : SystemFonts.MessageBoxFont;
            if (IsFolder)
            {
                int iw = (int)(30 * Dpi);
                using (Font icon = new Font("Segoe Fluent Icons", f.Size * 1.5f))
                    TextRenderer.DrawText(g, "", icon, new Rectangle(pad, 0, iw, Height), Color.FromArgb(214, 160, 40),
                        TextFormatFlags.VerticalCenter | TextFormatFlags.HorizontalCenter | TextFormatFlags.NoPrefix);
                using (Font big = new Font(f.FontFamily, f.Size * 1.25f))
                    TextRenderer.DrawText(g, Title, big, new Rectangle(pad + iw + (int)(6 * Dpi), 0, Width - pad * 2 - iw, Height), Color.FromArgb(30, 30, 30),
                        TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
                return;
            }
            Rectangle ir = new Rectangle(pad, pad, ImgSize, ImgSize);
            using (LinearGradientBrush lg = new LinearGradientBrush(ir, Color.FromArgb(250, 250, 252), Color.FromArgb(226, 229, 234), 90f)) g.FillRectangle(lg, ir);
            if (Image != null)
            {
                if (scaled == null || scaledFor != ImgSize)
                {
                    if (scaled != null) scaled.Dispose();
                    scaled = new Bitmap(ImgSize, ImgSize, PixelFormat.Format32bppPArgb);
                    using (Graphics sg = Graphics.FromImage(scaled))
                    {
                        sg.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        sg.PixelOffsetMode = PixelOffsetMode.HighQuality;
                        float k = Math.Min((float)ImgSize / Image.Width, (float)ImgSize / Image.Height);
                        float w = Image.Width * k, h = Image.Height * k;
                        sg.DrawImage(Image, (ImgSize - w) / 2, (ImgSize - h) / 2, w, h);
                    }
                    scaledFor = ImgSize;
                }
                g.DrawImageUnscaled(scaled, ir.X, ir.Y);
            }
            else
            {
                TextRenderer.DrawText(g, Busy ? "Rendering…" : (Pending ? "Waiting…" : "No preview"), f, ir, Color.Gray,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
            }
            Rectangle tr = new Rectangle(pad, ir.Bottom + (int)(6 * Dpi), Width - pad * 2, (int)(22 * Dpi));
            using (Font bold = new Font(f.FontFamily, f.Size * 1.1f, FontStyle.Bold))
                TextRenderer.DrawText(g, Title, bold, tr, Color.FromArgb(25, 25, 25), TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix | TextFormatFlags.Left);
            Rectangle sr = new Rectangle(pad, tr.Bottom, Width - pad * 2, (int)(20 * Dpi));
            string sub = DateText + (string.IsNullOrEmpty(Info) ? "" : "   ·   " + Info);
            TextRenderer.DrawText(g, sub, f, sr, Color.FromArgb(105, 105, 105), TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix | TextFormatFlags.Left);
        }

        static GraphicsPath Round(Rectangle r, int rad)
        {
            GraphicsPath p = new GraphicsPath();
            int d = rad * 2;
            p.AddArc(r.X, r.Y, d, d, 180, 90);
            p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            p.CloseFigure();
            return p;
        }
    }

    class MainForm : Form
    {
        readonly string settingsPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "print-previews", "settings.txt");
        readonly string desktop = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
        readonly string home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        TextBox address, search;
        Button up, browse, places, slicerButton;
        public const string AppName = "P'lisp Model Previews";
        ComboBox sort;
        TrackBar sizeBar;
        CheckBox subfolders;
        FlowLayoutPanel flow;
        Label status;
        ContextMenuStrip placesMenu, tileMenu;
        string folder;
        List<Tile> tiles = new List<Tile>();
        int generation, running;
        readonly int maxJobs = Math.Max(2, Math.Min(4, Environment.ProcessorCount / 2));
        float dpi = 1;
        Tile menuTile;
        public string ShotPath; public int ShotDelay;
        public void ShotSetup(int size, string filter, bool sub) { sizeBar.Value = size; subfolders.Checked = sub; search.Text = filter; }
        void TakeShot(string shot) { using (Bitmap b = new Bitmap(Width, Height)) { DrawToBitmap(b, new Rectangle(0, 0, Width, Height)); b.Save(shot, ImageFormat.Png); } Close(); }
        protected override void OnShown(EventArgs e) { base.OnShown(e); Pump(); }
        string lastOpened; DateTime lastOpenedAt;

        public MainForm(string startFolder)
        {
            Text = AppName;
            Font = SystemFonts.MessageBoxFont;
            using (Graphics g = CreateGraphics()) dpi = g.DpiX / 96f;
            ClientSize = new Size((int)(1400 * dpi), (int)(900 * dpi));
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Color.FromArgb(243, 243, 243);
            try { Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath); } catch { }
            KeyPreview = true;
            AllowDrop = true;

            Panel bar = new Panel { Dock = DockStyle.Top, Height = (int)(44 * dpi), Padding = new Padding((int)(8 * dpi), (int)(8 * dpi), (int)(8 * dpi), (int)(6 * dpi)), BackColor = Color.White };
            up = MakeButton("↑ Up", 70); up.Click += delegate { GoUp(); };
            places = MakeButton("Places ▾", 90);
            browse = MakeButton("Browse…", 90); browse.Click += delegate { Browse(); };
            slicerButton = MakeButton("Slicer ▾", 80); slicerButton.Click += delegate { ShowSlicerMenu(); };
            address = new TextBox { Width = (int)(440 * dpi) };
            address.KeyDown += (s, e) => { if (e.KeyCode == Keys.Enter) { e.SuppressKeyPress = true; Navigate(address.Text.Trim('"', ' ')); } };
            search = new TextBox { Width = (int)(180 * dpi) };
            SetCue(search, "Filter by name");
            search.TextChanged += delegate { ApplyFilter(); };
            sort = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList, Width = (int)(110 * dpi) };
            sort.Items.AddRange(new object[] { "Name", "Newest first" });
            sort.SelectedIndex = 0;
            sort.SelectedIndexChanged += delegate { if (folder != null) LoadFolder(folder); SaveSettings(); };
            subfolders = new CheckBox { Text = "Include subfolders", AutoSize = true };
            subfolders.CheckedChanged += delegate { if (folder != null) LoadFolder(folder); SaveSettings(); };
            sizeBar = new TrackBar { Minimum = 200, Maximum = 640, TickStyle = TickStyle.None, Width = (int)(150 * dpi), Value = 400, SmallChange = 20, LargeChange = 60 };
            sizeBar.ValueChanged += delegate { Resize_(); };
            sizeBar.MouseUp += delegate { SaveSettings(); };

            FlowLayoutPanel top = new FlowLayoutPanel { Dock = DockStyle.Fill, WrapContents = false, AutoSize = false };
            Control[] items = { up, places, address, browse, slicerButton, Spacer(12), search, sort, subfolders, new Label { Text = "Size", AutoSize = true, Padding = new Padding(0, (int)(5 * dpi), 0, 0) }, sizeBar };
            foreach (Control c in items) { c.Margin = new Padding(0, 0, (int)(6 * dpi), 0); top.Controls.Add(c); }
            subfolders.Padding = new Padding(0, (int)(4 * dpi), 0, 0);
            bar.Controls.Add(top);

            flow = new FlowLayoutPanel { Dock = DockStyle.Fill, AutoScroll = true, Padding = new Padding((int)(10 * dpi)), BackColor = BackColor };
            flow.Scroll += delegate { Pump(); };
            flow.MouseWheel += delegate { BeginInvoke(new Action(Pump)); };
            flow.MouseEnter += delegate { if (!search.Focused && !address.Focused) flow.Focus(); };

            status = new Label { Dock = DockStyle.Bottom, Height = (int)(26 * dpi), TextAlign = ContentAlignment.MiddleLeft, Padding = new Padding((int)(10 * dpi), 0, 0, 0), BackColor = Color.White, ForeColor = Color.FromArgb(80, 80, 80) };

            Controls.Add(flow);
            Controls.Add(bar);
            Controls.Add(status);

            placesMenu = new ContextMenuStrip();
            places.Click += delegate { BuildPlaces(); placesMenu.Show(places, new Point(0, places.Height)); };

            tileMenu = new ContextMenuStrip();
            ToolStripItem openItem = tileMenu.Items.Add("Open", null, delegate { if (menuTile != null) OpenTile(menuTile, true); });
            tileMenu.Opening += delegate { openItem.Text = "Open in " + SlicerName(); };
            tileMenu.Items.Add("Show in Explorer", null, delegate { if (menuTile != null) Process.Start("explorer.exe", "/select,\"" + menuTile.FullPath + "\""); });
            tileMenu.Items.Add("Copy path", null, delegate { if (menuTile != null) Clipboard.SetText(menuTile.FullPath); });
            tileMenu.Items.Add("Render again", null, delegate { if (menuTile != null) { Cache.Forget(menuTile.FullPath); menuTile.SetImage(null); menuTile.Pending = true; Pump(); } });

            DragEnter += (s, e) => { if (e.Data.GetDataPresent(DataFormats.FileDrop)) e.Effect = DragDropEffects.Link; };
            DragDrop += (s, e) =>
            {
                string[] f = (string[])e.Data.GetData(DataFormats.FileDrop);
                if (f != null && f.Length > 0) Navigate(Directory.Exists(f[0]) ? f[0] : Path.GetDirectoryName(f[0]));
            };
            KeyDown += (s, e) =>
            {
                if (e.KeyCode == Keys.Back && !address.Focused && !search.Focused) { GoUp(); e.Handled = true; }
                if (e.KeyCode == Keys.F5) { if (folder != null) LoadFolder(folder); }
                if (e.Control && e.KeyCode == Keys.F) { search.Focus(); e.SuppressKeyPress = true; }
            };
            Resize += delegate { Pump(); };

            LoadSettings(startFolder);
        }

        Control Spacer(int w) { return new Label { Width = (int)(w * dpi), Text = "" }; }

        Button MakeButton(string text, int w)
        {
            Button b = new Button { Text = text, Width = (int)(w * dpi), Height = (int)(28 * dpi), FlatStyle = FlatStyle.System };
            return b;
        }

        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr w, string l);
        static void SetCue(TextBox t, string cue) { t.HandleCreated += delegate { SendMessage(t.Handle, 0x1501, (IntPtr)1, cue); }; }

        // ---- settings
        void LoadSettings(string startFolder)
        {
            Dictionary<string, string> s = new Dictionary<string, string>();
            try { foreach (string l in File.ReadAllLines(settingsPath)) { int i = l.IndexOf('='); if (i > 0) s[l.Substring(0, i)] = l.Substring(i + 1); } } catch { }
            string v;
            int n;
            if (s.TryGetValue("size", out v) && int.TryParse(v, out n)) sizeBar.Value = Math.Max(sizeBar.Minimum, Math.Min(sizeBar.Maximum, n));
            if (s.TryGetValue("sort", out v) && int.TryParse(v, out n) && n >= 0 && n < sort.Items.Count) sort.SelectedIndex = n;
            if (s.TryGetValue("sub", out v)) subfolders.Checked = v == "1";
            if (s.TryGetValue("slicer", out v) && v.Length > 0) slicerPath = v;
            if (s.TryGetValue("recent", out v)) recent = v.Split('|').Where(x => x.Length > 0).ToList();
            string f = startFolder;
            if ((f == null || !Directory.Exists(f)) && s.TryGetValue("folder", out v) && Directory.Exists(v)) f = v;
            if (f == null || !Directory.Exists(f)) f = Path.Combine(home, "Downloads");
            if (!Directory.Exists(f)) f = home;
            Navigate(f);
        }

        void SaveSettings()
        {
            if (ShotPath != null || ShotDelay > 0) return;  // self-test runs leave the user's settings alone
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(settingsPath));
                File.WriteAllLines(settingsPath, new string[] { "folder=" + folder, "size=" + sizeBar.Value, "sort=" + sort.SelectedIndex,
                    "sub=" + (subfolders.Checked ? "1" : "0"), "slicer=" + (slicerPath ?? ""), "recent=" + string.Join("|", recent) });
            }
            catch { }
        }

        // ---- slicer: auto-detected, or chosen once with "Slicer ▾ → Choose slicer…"
        string slicerPath;
        List<string> recent = new List<string>();

        string Slicer()
        {
            if (slicerPath == "shell") return null;
            if (!string.IsNullOrEmpty(slicerPath) && File.Exists(slicerPath)) return slicerPath;
            return FindPrusa();
        }

        string SlicerName()
        {
            string s = Slicer();
            if (s == null) return "your slicer";
            try { string pn = FileVersionInfo.GetVersionInfo(s).ProductName; if (!string.IsNullOrEmpty(pn)) return pn.Trim(); } catch { }
            return Path.GetFileNameWithoutExtension(s);
        }

        void ShowSlicerMenu()
        {
            ContextMenuStrip m = new ContextMenuStrip();
            string cur = Slicer();
            ToolStripMenuItem now = new ToolStripMenuItem("Opens in: " + (cur ?? "the app Windows uses for each file type")) { Enabled = false };
            m.Items.Add(now);
            m.Items.Add(new ToolStripSeparator());
            m.Items.Add("Choose slicer…", null, delegate
            {
                using (OpenFileDialog d = new OpenFileDialog())
                {
                    d.Title = "Pick the slicer program (for example prusa-slicer.exe)";
                    d.Filter = "Programs (*.exe)|*.exe";
                    if (cur != null) d.InitialDirectory = Path.GetDirectoryName(cur);
                    if (d.ShowDialog(this) == DialogResult.OK) { slicerPath = d.FileName; SaveSettings(); UpdateStatus(); }
                }
            });
            m.Items.Add("Auto-detect PrusaSlicer", null, delegate { slicerPath = null; SaveSettings(); UpdateStatus(); });
            m.Items.Add("Use the app Windows opens each file type with", null, delegate { slicerPath = "shell"; SaveSettings(); UpdateStatus(); });
            m.Show(slicerButton, new Point(0, slicerButton.Height));
        }

        void RememberRecent(string f)
        {
            recent.RemoveAll(x => string.Equals(x, f, StringComparison.OrdinalIgnoreCase));
            recent.Insert(0, f);
            if (recent.Count > 8) recent.RemoveRange(8, recent.Count - 8);
        }

        void BuildPlaces()
        {
            placesMenu.Items.Clear();
            foreach (string r in recent)
            {
                if (!Directory.Exists(r)) continue;
                string target = r;
                placesMenu.Items.Add(r, null, delegate { Navigate(target); });
            }
            if (placesMenu.Items.Count > 0) placesMenu.Items.Add(new ToolStripSeparator());
            string[][] p = {
                new string[] { "Downloads", Path.Combine(home, "Downloads") },
                new string[] { "Desktop", desktop },
                new string[] { "Documents", Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments) },
                new string[] { "OneDrive", Path.Combine(home, "OneDrive") } };
            foreach (string[] e in p)
            {
                if (!Directory.Exists(e[1])) continue;
                string target = e[1];
                placesMenu.Items.Add(e[0], null, delegate { Navigate(target); });
            }
        }

        void Browse()
        {
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.SelectedPath = folder ?? "";
                d.Description = "Pick a folder of 3D print files";
                if (d.ShowDialog(this) == DialogResult.OK) Navigate(d.SelectedPath);
            }
        }

        void GoUp()
        {
            if (folder == null) return;
            DirectoryInfo p = Directory.GetParent(folder);
            if (p != null) Navigate(p.FullName);
        }

        void Navigate(string f)
        {
            if (string.IsNullOrEmpty(f) || !Directory.Exists(f)) { System.Media.SystemSounds.Beep.Play(); return; }
            folder = Path.GetFullPath(f);
            RememberRecent(folder);
            address.Text = folder;
            search.Text = "";
            LoadFolder(folder);
            SaveSettings();
        }

        static bool IsModel(string p)
        {
            string e = Path.GetExtension(p).ToLowerInvariant();
            return e == ".3mf" || e == ".stl" || e == ".obj";
        }

        // ---- folder watcher: new, deleted, renamed or re-saved files update the view on their own
        FileSystemWatcher watcher;
        Timer refreshTimer;

        void Watch(string f)
        {
            if (watcher != null) { watcher.EnableRaisingEvents = false; watcher.Dispose(); watcher = null; }
            if (refreshTimer == null)
            {
                refreshTimer = new Timer { Interval = 800 };
                refreshTimer.Tick += delegate { refreshTimer.Stop(); if (folder != null && Directory.Exists(folder)) LoadFolder(folder, true); };
            }
            try
            {
                watcher = new FileSystemWatcher(f);
                watcher.IncludeSubdirectories = subfolders.Checked;
                watcher.NotifyFilter = NotifyFilters.FileName | NotifyFilters.DirectoryName | NotifyFilters.LastWrite | NotifyFilters.Size;
                watcher.InternalBufferSize = 64 * 1024;
                // events arrive on a pool thread; hop to the UI thread, and drop any that come before the window exists
                FileSystemEventHandler h = (s, e) => OnUi(() => QueueRefresh(e.FullPath));
                watcher.Created += h; watcher.Deleted += h; watcher.Changed += h;
                watcher.Renamed += (s, e) => OnUi(() => { refreshTimer.Stop(); refreshTimer.Start(); });
                watcher.Error += (s, e) => OnUi(() => { refreshTimer.Stop(); refreshTimer.Start(); });
                watcher.EnableRaisingEvents = true;
            }
            catch { watcher = null; }
        }

        void OnUi(Action a) { try { if (IsHandleCreated && !IsDisposed) BeginInvoke(a); } catch (InvalidOperationException) { } }

        void QueueRefresh(string path)
        {
            // ignore churn on files we do not show (gcode exports, temp files), but not folder changes
            if (!IsModel(path) && File.Exists(path)) return;
            refreshTimer.Stop(); refreshTimer.Start();  // debounce: a save or copy fires many events
        }

        void LoadFolder(string f) { LoadFolder(f, false); }

        void LoadFolder(string f, bool keep)
        {
            Dictionary<string, Tile> old = new Dictionary<string, Tile>(StringComparer.OrdinalIgnoreCase);
            Point scroll = new Point(-flow.AutoScrollPosition.X, -flow.AutoScrollPosition.Y);
            flow.SuspendLayout();
            if (keep)
            {
                foreach (Tile t in tiles) old[TileKey(t)] = t;
            }
            else
            {
                generation++;
                running = 0;
                foreach (Tile t in tiles) { if (t.Image != null) t.Image.Dispose(); t.Dispose(); }
                Watch(f);
            }
            flow.Controls.Clear();
            tiles.Clear();
            Text = AppName + " — " + Path.GetFileName(f.TrimEnd('\\'));

            List<Tile> folders = new List<Tile>(), models = new List<Tile>();
            try
            {
                foreach (string d in Directory.GetDirectories(f).OrderBy(x => x, StringComparer.CurrentCultureIgnoreCase))
                {
                    if ((new DirectoryInfo(d).Attributes & FileAttributes.Hidden) != 0) continue;
                    Tile t = new Tile { FullPath = d, IsFolder = true, Title = Path.GetFileName(d), Pending = false, Dpi = dpi };
                    folders.Add(t);
                }
                IEnumerable<string> files = subfolders.Checked ? SafeFiles(f) : Directory.GetFiles(f);
                foreach (string p in files.Where(IsModel))
                {
                    DateTime m = File.GetLastWriteTime(p);
                    string title = Path.GetFileNameWithoutExtension(p);
                    if (subfolders.Checked)
                    {
                        string rel = Path.GetDirectoryName(p).Substring(f.TrimEnd('\\').Length).Trim('\\');
                        if (rel.Length > 0) title = rel + "\\" + title;
                    }
                    string ext = Path.GetExtension(p).ToLowerInvariant();
                    if (ext != ".3mf") title += " (" + ext.Substring(1) + ")";
                    models.Add(new Tile { FullPath = p, Title = title, Modified = m, Length = SafeLength(p), DateText = m.ToString("d MMM yyyy"), Dpi = dpi });
                }
            }
            catch (Exception ex) { status.Text = ex.Message; }

            if (sort.SelectedIndex == 1) models = models.OrderByDescending(t => t.Modified).ToList();
            else models = models.OrderBy(t => t.Title, StringComparer.CurrentCultureIgnoreCase).ToList();
            if (subfolders.Checked) folders.Clear();

            string q = search.Text.Trim();
            foreach (Tile t in folders.Concat(models))
            {
                Tile tile = t;
                Tile prev;
                if (keep && old.TryGetValue(TileKey(t), out prev))
                {
                    old.Remove(TileKey(t));
                    t.Dispose();
                    tiles.Add(prev);   // unchanged file: keep its preview
                    continue;
                }
                tile.Visible = tile.Match = q.Length == 0 || tile.Title.IndexOf(q, StringComparison.CurrentCultureIgnoreCase) >= 0;
                tile.ApplySize(sizeBar.Value);
                tile.Margin = new Padding((int)(6 * dpi));
                tile.MouseUp += (s, e) =>
                {
                    if (e.Button == MouseButtons.Left) OpenTile(tile, false);
                    else if (e.Button == MouseButtons.Right && !tile.IsFolder) { menuTile = tile; tileMenu.Show(tile, e.Location); }
                };
                tiles.Add(tile);
            }
            foreach (Tile gone in old.Values) { if (gone.Image != null) gone.Image.Dispose(); gone.Dispose(); }
            flow.Controls.AddRange(tiles.ToArray());
            flow.ResumeLayout();
            flow.AutoScrollPosition = keep ? scroll : new Point(0, 0);
            UpdateStatus();
            Pump();
        }

        static string TileKey(Tile t)
        {
            return (t.IsFolder ? "d|" : "f|") + t.FullPath + "|" + (t.IsFolder ? 0 : t.Modified.Ticks) + "|" + (t.IsFolder ? 0 : t.Length);
        }

        static long SafeLength(string p) { try { return new FileInfo(p).Length; } catch { return -1; } }

        static IEnumerable<string> SafeFiles(string root)
        {
            Stack<string> st = new Stack<string>();
            st.Push(root);
            while (st.Count > 0)
            {
                string d = st.Pop();
                string[] fs = new string[0], ds = new string[0];
                try { fs = Directory.GetFiles(d); ds = Directory.GetDirectories(d); } catch { }
                foreach (string x in fs) yield return x;
                foreach (string x in ds) st.Push(x);
            }
        }

        void ApplyFilter()
        {
            string q = search.Text.Trim();
            flow.SuspendLayout();
            foreach (Tile t in tiles) t.Visible = t.Match = q.Length == 0 || t.Title.IndexOf(q, StringComparison.CurrentCultureIgnoreCase) >= 0;
            flow.ResumeLayout();
            UpdateStatus();
            Pump();
        }

        void Resize_()
        {
            flow.SuspendLayout();
            foreach (Tile t in tiles) t.ApplySize(sizeBar.Value);
            flow.ResumeLayout();
            Pump();
        }

        void OpenTile(Tile t, bool force)
        {
            if (t.IsFolder) { Navigate(t.FullPath); return; }
            if (!force && lastOpened == t.FullPath && (DateTime.Now - lastOpenedAt).TotalSeconds < 3) return;
            lastOpened = t.FullPath; lastOpenedAt = DateTime.Now;
            string exe = Slicer();
            try
            {
                if (exe != null) Process.Start(new ProcessStartInfo(exe, "\"" + t.FullPath + "\"") { UseShellExecute = false });
                else Process.Start(new ProcessStartInfo(t.FullPath) { UseShellExecute = true });
                status.Text = "Opening " + Path.GetFileName(t.FullPath) + " in " + SlicerName() + "…";
            }
            catch (Exception ex) { MessageBox.Show(this, ex.Message, "Could not open the slicer"); }
        }

        static string prusaCache;
        static string FindPrusa()
        {
            if (prusaCache != null && File.Exists(prusaCache)) return prusaCache;
            string[] cands = {
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "Prusa3D", "PrusaSlicer", "prusa-slicer.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "PrusaSlicer", "prusa-slicer.exe") };
            foreach (string c in cands) if (File.Exists(c)) return prusaCache = c;
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\prusa-slicer.exe"))
                {
                    string v = k != null ? k.GetValue(null) as string : null;
                    if (v != null && File.Exists(v)) return prusaCache = v;
                }
            }
            catch { }
            return null;
        }

        // ---- background rendering, visible tiles first
        void Pump()
        {
            if (IsDisposed || !IsHandleCreated) return;
            Rectangle view = flow.ClientRectangle;
            while (running < maxJobs)
            {
                Tile next = null;
                foreach (Tile t in tiles)
                {
                    if (!t.Pending || t.Busy || t.IsFolder || !t.Match) continue;
                    if (view.IntersectsWith(t.Bounds)) { next = t; break; }
                    if (next == null) next = t;
                }
                if (next == null) break;
                StartJob(next);
            }
            UpdateStatus();
        }

        void StartJob(Tile t)
        {
            int gen = generation;
            t.Busy = true; t.Invalidate();
            running++;
            string path = t.FullPath;
            Task.Factory.StartNew(() =>
            {
                try { return Cache.Get(path); }
                catch (Exception ex) { return new RenderResult { Error = ex.Message }; }
            }, TaskCreationOptions.LongRunning).ContinueWith(task =>
            {
                if (IsDisposed) return;
                BeginInvoke(new Action(() =>
                {
                    if (gen != generation) { if (task.Result.Image != null) task.Result.Image.Dispose(); return; }
                    running--;
                    t.Busy = false; t.Pending = false;
                    RenderResult r = task.Result;
                    t.Info = r.Info ?? "";
                    t.SetImage(r.Image);
                    Pump();
                }));
            });
        }

        void UpdateStatus()
        {
            int models = tiles.Count(t => !t.IsFolder), shown = tiles.Count(t => !t.IsFolder && t.Match), left = tiles.Count(t => !t.IsFolder && t.Pending);
            string s = models + " models";
            if (shown != models) s = shown + " of " + models + " models shown";
            if (left > 0) s += "   ·   rendering previews, " + left + " left";
            if (ShotPath != null && running == 0 && left == 0 && IsHandleCreated)
            {
                string shot = ShotPath; ShotPath = null;
                Timer st = new Timer { Interval = Math.Max(50, ShotDelay) }; st.Tick += (s2, e2) => { st.Stop(); TakeShot(shot); }; st.Start();
            }
            s += "   ·   click a model to open it in " + SlicerName() + ", right-click for more";
            status.Text = s;
        }
    }
}
