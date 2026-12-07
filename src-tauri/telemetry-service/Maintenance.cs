using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

internal static class Maintenance
{
    private const string Name = "MijiaDesktopTelemetry";
    private static int NoDelay;
    private static string DirectoryPath => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), Name);
    private static string Executable => Path.Combine(DirectoryPath, "mijia-telemetry-service.exe");
    private static string ImagePath => "\"" + Executable + "\"";

    private static bool IsProtectedImage() =>
        string.Equals(Dependencies.Executable(), Executable, StringComparison.OrdinalIgnoreCase) &&
        new[] { DirectoryPath, Executable }.All(path => (File.GetAttributes(path) & FileAttributes.ReparsePoint) == 0);

    internal static int Run(string command, string? local = null)
    {
        try
        {
            if (!IsProtectedImage()) return 2;
            if (command == "--deploy-pawnio") return PawnIo.Deploy(DirectoryPath, Executable, local);
            using var database = OpenSCManager(null, null, 3);
            if (database.IsInvalid) throw Error();
            using var service = OpenService(database, Name, 0x10037);
            int openError = Marshal.GetLastWin32Error();
            if (service.IsInvalid && openError != 1060) throw new Win32Exception(openError);
            if (!service.IsInvalid) Verify(service);
            if (command == "--install-service")
            {
                if (!service.IsInvalid)
                {
                    if (!ChangeServiceConfig(service, uint.MaxValue, 2, uint.MaxValue, null, null,
                        IntPtr.Zero, null, null, null, null) || !ChangeServiceConfig2(service, 3, ref NoDelay))
                        throw Error();
                    Start(service);
                }
                else
                {
                    using var created = CreateService(database, Name, "Mijia Desktop Hardware Telemetry",
                        0x10037, 0x10, 2, 1, ImagePath, null, IntPtr.Zero, null, null, null);
                    if (created.IsInvalid) throw Error();
                    try { Start(created); }
                    catch { DeleteService(created); throw; }
                }
            }
            else if (!service.IsInvalid)
            {
                Stop(service);
                if (command == "--remove-service" && !DeleteService(service) &&
                    Marshal.GetLastWin32Error() != 1072) throw Error();
            }
            return 0;
        }
        catch (Exception e) when (e is Win32Exception or IOException or InvalidOperationException or UnauthorizedAccessException)
        {
            Console.Error.WriteLine(e.GetType().Name);
            return 2;
        }
    }

    // This bounded child prepares data only. The parent checks the pinned bytes again before launch.
    internal static int PreparePawnIo(Guid id, bool download)
    {
        try
        {
            return IsProtectedImage() ? PawnIo.Prepare(DirectoryPath, id, download) : 2;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or InvalidOperationException
            or System.Net.Http.HttpRequestException or OperationCanceledException or Win32Exception)
        {
            Console.Error.WriteLine(e.GetType().Name);
            return 2;
        }
    }

    private static void Verify(ScHandle service)
    {
        QueryServiceConfig(service, IntPtr.Zero, 0, out var needed);
        if (needed == 0 || needed > 8192) throw Error();
        var buffer = Marshal.AllocHGlobal((int)needed);
        try
        {
            if (!QueryServiceConfig(service, buffer, needed, out _)) throw Error();
            var config = Marshal.PtrToStructure<Config>(buffer);
            if (config.Type != 0x10 || !string.Equals(Marshal.PtrToStringUni(config.Image), ImagePath, StringComparison.OrdinalIgnoreCase)
                || !string.Equals(Marshal.PtrToStringUni(config.Account), "LocalSystem", StringComparison.OrdinalIgnoreCase))
                throw new InvalidOperationException("Unexpected SCM configuration.");
        }
        finally { Marshal.FreeHGlobal(buffer); }
    }

    private static ServiceStatus Query(ScHandle handle)
    {
        if (!QueryServiceStatusEx(handle, 0, out var status, Marshal.SizeOf<ServiceStatus>(), out _)) throw Error();
        return status;
    }

    private static void Start(ScHandle handle)
    {
        if (!StartService(handle, 0, IntPtr.Zero) && Marshal.GetLastWin32Error() != 1056) throw Error();
        WaitFor(handle, 4, 2);
    }

    private static void Stop(ScHandle handle)
    {
        var status = Query(handle);
        if (status.State == 1) return;
        Process? process = null;
        try
        {
            if (status.Pid > 0)
            {
                try { process = Process.GetProcessById((int)status.Pid); }
                catch (ArgumentException) { }
            }
            if (status.State != 3 && !ControlService(handle, 1, out _) && Marshal.GetLastWin32Error() != 1062) throw Error();
            WaitFor(handle, 1, 3);
            if (process is not null && !process.WaitForExit(5000))
                throw new InvalidOperationException("Service process has not exited.");
        }
        finally { process?.Dispose(); }
    }

    private static void WaitFor(ScHandle handle, uint target, uint pending)
    {
        var end = Dependencies.Uptime() + 25000;
        while (Dependencies.Uptime() < end)
        {
            var current = Query(handle).State;
            if (current == target) return;
            if (current != pending) break;
            Thread.Sleep(100);
        }
        throw new InvalidOperationException("Unexpected SCM state.");
    }

    private static Win32Exception Error() => new(Marshal.GetLastWin32Error());

    private sealed class ScHandle : SafeHandleZeroOrMinusOneIsInvalid
    {
        private ScHandle() : base(ownsHandle: true) { }
        protected override bool ReleaseHandle() => CloseServiceHandle(handle);
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Config
    {
        public uint Type, Start, Error;
        public IntPtr Image, Group;
        public uint Tag;
        public IntPtr Dependencies, Account, Display;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct ServiceStatus { public uint Type, State, Accepted, Win32, Specific, Checkpoint, WaitHint, Pid, Flags; }

    [DllImport("advapi32.dll", EntryPoint = "OpenSCManagerW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern ScHandle OpenSCManager(string? host, string? database, int access);
    [DllImport("advapi32.dll", EntryPoint = "OpenServiceW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern ScHandle OpenService(ScHandle database, string name, int access);
    [DllImport("advapi32.dll", EntryPoint = "CreateServiceW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern ScHandle CreateService(ScHandle database, string name, string display, int access, int type,
        int start, int error, string path, string? group, IntPtr tag, string? dependencies, string? account, string? password);
    [DllImport("advapi32.dll", EntryPoint = "ChangeServiceConfigW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool ChangeServiceConfig(ScHandle service, uint type, uint start, uint error, string? path,
        string? group, IntPtr tag, string? dependencies, string? account, string? password, string? display);
    [DllImport("advapi32.dll", EntryPoint = "ChangeServiceConfig2W", SetLastError = true)]
    private static extern bool ChangeServiceConfig2(ScHandle service, uint level, ref int option);
    [DllImport("advapi32.dll", EntryPoint = "QueryServiceConfigW", SetLastError = true)]
    private static extern bool QueryServiceConfig(ScHandle service, IntPtr config, uint bytes, out uint needed);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool QueryServiceStatusEx(ScHandle service, int type, out ServiceStatus status, int length, out uint needed);
    [DllImport("advapi32.dll", EntryPoint = "StartServiceW", SetLastError = true)]
    private static extern bool StartService(ScHandle service, int argc, IntPtr argv);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool ControlService(ScHandle service, int command, out ServiceStatus status);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool DeleteService(ScHandle service);
    [DllImport("advapi32.dll")]
    private static extern bool CloseServiceHandle(IntPtr handle);
}
