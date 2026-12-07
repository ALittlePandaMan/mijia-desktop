using System.Diagnostics;
using System.Net.Http;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Microsoft.Win32;

internal static class PawnIo
{
    private const string DownloadUrl = "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe";
    private const string Sha256 = "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032";
    private const int MaxBytes = 4 * 1024 * 1024;
    private const int Timeout = 1460;

    private static string Candidate(string directory, Guid id) => Path.Combine(directory, $"pawnio-{id:N}.exe");

    internal static int Deploy(string directory, string executable, string? local)
    {
        using var registered = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\PawnIO");
        if (registered != null) return 0;
        var id = Guid.NewGuid();
        var file = Candidate(directory, id);
        try
        {
            if (local != null)
            {
                // A local test input can only provide bytes, never an executable command.
                var source = Path.GetFullPath(local);
                if (source.Length < 3 || source[1] != ':' ||
                    (File.GetAttributes(source) & FileAttributes.ReparsePoint) != 0) return 2;
                using var input = File.OpenRead(source);
                using var output = new FileStream(file, FileMode.CreateNew, FileAccess.Write, FileShare.None);
                Copy(input, output, CancellationToken.None).GetAwaiter().GetResult();
            }
            var prepared = Run(executable, $"--prepare-pawnio {id:N} {(local == null ? "download" : "local")}",
                directory, 15000);
            if (prepared != 0) return prepared;
            if ((File.GetAttributes(file) & FileAttributes.ReparsePoint) != 0) return 2;
            using var verified = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.Read);
            return Matches(verified) ? Run(file, "-install -silent", directory, 20000) : 2;
        }
        finally { File.Delete(file); }
    }

    internal static int Prepare(string directory, Guid id, bool download)
    {
        var file = Candidate(directory, id);
        if (download)
        {
            using var timeout = new CancellationTokenSource(12000);
            Download(file, timeout.Token).GetAwaiter().GetResult();
        }
        if ((File.GetAttributes(file) & FileAttributes.ReparsePoint) != 0) return 2;
        using var verified = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.Read);
        return Matches(verified) && Trusted(file, verified) ? 0 : 2;
    }

    private static async Task Download(string path, CancellationToken cancel)
    {
        using var handler = new HttpClientHandler { AllowAutoRedirect = false, UseCookies = false };
        using var client = new HttpClient(handler);
        var uri = new Uri(DownloadUrl);
        for (int hop = 0; hop < 4; hop++)
        {
            using var response = await client.GetAsync(uri, HttpCompletionOption.ResponseHeadersRead, cancel);
            if ((int)response.StatusCode is >= 300 and < 400 && response.Headers.Location is Uri redirect)
            {
                uri = new Uri(uri, redirect);
                if (uri.Scheme != Uri.UriSchemeHttps || uri.Port != 443 || uri.UserInfo.Length != 0 ||
                    uri.Host is not ("github.com" or "release-assets.githubusercontent.com" or "objects.githubusercontent.com"))
                    throw new InvalidDataException("Invalid PawnIO download redirect.");
                continue;
            }
            response.EnsureSuccessStatusCode();
            if (response.Content.Headers.ContentLength > MaxBytes)
                throw new InvalidDataException("PawnIO download exceeds its limit.");
            using var input = await response.Content.ReadAsStreamAsync();
            using var output = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None);
            await Copy(input, output, cancel);
            return;
        }
        throw new InvalidDataException("Too many PawnIO download redirects.");
    }

    private static async Task Copy(Stream input, Stream output, CancellationToken cancel)
    {
        var buffer = new byte[16384];
        int total = 0;
        int count;
        while ((count = await input.ReadAsync(buffer, 0, buffer.Length, cancel)) != 0)
        {
            total += count;
            if (total > MaxBytes) throw new InvalidDataException("PawnIO installer exceeds its limit.");
            await output.WriteAsync(buffer, 0, count, cancel);
        }
    }

    private static bool Matches(FileStream file)
    {
        if (file.Length == 0 || file.Length > MaxBytes) return false;
        using var hash = SHA256.Create();
        return string.Equals(BitConverter.ToString(hash.ComputeHash(file)).Replace("-", ""),
            Sha256, StringComparison.OrdinalIgnoreCase);
    }

    private static int Run(string executable, string arguments, string directory, int milliseconds)
    {
        using var child = Process.Start(new ProcessStartInfo(executable, arguments) {
            UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = directory,
        });
        if (child == null) return 2;
        if (child.WaitForExit(milliseconds)) return child.ExitCode;
        try { child.Kill(); } catch (InvalidOperationException) { }
        child.WaitForExit(1000);
        return Timeout;
    }

    private static bool Trusted(string path, FileStream bytes)
    {
        var file = new TrustFile {
            Size = Marshal.SizeOf<TrustFile>(), Path = path, File = bytes.SafeFileHandle.DangerousGetHandle(),
        };
        var native = Marshal.AllocHGlobal(file.Size);
        Marshal.StructureToPtr(file, native, false);
        var data = new TrustData {
            Size = Marshal.SizeOf<TrustData>(), Ui = 2, Revocation = 1, Choice = 1, File = native,
            Action = 1, Flags = 0x80,
        };
        var policy = new Guid("00AAC56B-CD44-11D0-8CC2-00C04FC295EE");
        try { return WinVerifyTrust(new IntPtr(-1), ref policy, ref data) == 0; }
        finally
        {
            data.Action = 2;
            WinVerifyTrust(new IntPtr(-1), ref policy, ref data);
            Marshal.DestroyStructure<TrustFile>(native);
            Marshal.FreeHGlobal(native);
        }
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct TrustFile
    {
        public int Size;
        public string Path;
        public IntPtr File, KnownSubject;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct TrustData
    {
        public int Size;
        public IntPtr PolicyCallback, SipClient;
        public uint Ui, Revocation, Choice;
        public IntPtr File;
        public uint Action;
        public IntPtr State, Url;
        public uint Flags, UiContext;
        public IntPtr SignatureSettings;
    }

    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [DllImport("wintrust.dll", ExactSpelling = true)]
    private static extern int WinVerifyTrust(IntPtr window, ref Guid policy, ref TrustData data);
}
