using System.Diagnostics;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Runtime.Serialization;
using System.Text;
using Microsoft.Win32.SafeHandles;

internal static partial class Program
{
    private const string ServiceName = "MijiaDesktopTelemetry";
    private const string PipeName = @"\\.\pipe\io.mijiadesktop.telemetry.v1";
    private const int MaxFrame = 8192;
    private static readonly byte[] Newline = [(byte)'\n'];
    private static readonly CancellationTokenSource Stop = new();
    private static readonly ServiceMain Entry = RunService;
    private static readonly ServiceHandler Handler = Control;
    private static readonly Snapshot Empty = new(1, 0, []);
    private static Snapshot _snapshot = Empty;
    private static long _lastClient;
    private static int _powerGeneration;
    private static IntPtr _status;

    private static int Main(string[] args)
    {
        var command = args.Length > 0 ? args[0] : "";
        if (args.Length == 1 && command == "--self-test")
            return Sensors.SelfTest() == 0 && SelfTest() ? 0 : 2;
        if (args.Length == 1 && command == "--sensor-worker")
            return Sensors.RunWorker();
        if (args.Length == 2 && command == "--deploy-pawnio")
            return Maintenance.Run(command, args[1]);
        if (args.Length == 3 && command == "--prepare-pawnio" &&
            Guid.TryParseExact(args[1], "N", out var id) && args[2] is "local" or "download")
            return Maintenance.PreparePawnIo(id, args[2] == "download");
        if (args.Length == 1 && command is "--install-service" or "--stop-service" or "--remove-service" or "--deploy-pawnio")
            return Maintenance.Run(command);
        if (args.Length != 0)
            return 2;
        ServiceTableEntry[] entries = [new() { Name = ServiceName, Main = Entry }, default];
        return StartServiceCtrlDispatcher(entries) ? 0 : 2;
    }

    private static void RunService(int argc, IntPtr argv)
    {
        _status = RegisterServiceCtrlHandlerEx(ServiceName, Handler, IntPtr.Zero);
        if (_status == IntPtr.Zero) return;
        SetState(2, 0, 1, 1000);
        try
        {
            using var pipe = OpenPipe();
            // Readiness is the listening pipe; sensor enumeration starts after the first connection.
            SetState(4, 0x45, 0, 0);
            Listen(pipe, Stop.Token).GetAwaiter().GetResult();
        }
        catch (OperationCanceledException) when (Stop.IsCancellationRequested) { }
        catch (Exception error)
        {
            Console.Error.WriteLine(error.GetType().Name);
            SetState(1, 0, 0, 0, 1064);
            return;
        }
        SetState(1, 0, 0, 0);
    }

    private static uint Control(uint code, uint eventType, IntPtr eventData, IntPtr context)
    {
        if (code is 1 or 5)
        {
            SetState(3, 0, 1, 5000);
            Stop.Cancel();
        }
        else if (code == 13 && eventType is 4 or 7 or 18)
        {
            Interlocked.Increment(ref _powerGeneration);
            Volatile.Write(ref _lastClient, 0);
            Volatile.Write(ref _snapshot, Empty);
        }
        return 0;
    }

    private static async Task Listen(NamedPipeServerStream pipe, CancellationToken cancel)
    {
        using var shutdown = CancellationTokenSource.CreateLinkedTokenSource(cancel);
        Task? sampler = null;
        try
        {
            while (!cancel.IsCancellationRequested)
            {
                await pipe.WaitForConnectionAsync(cancel);
                Volatile.Write(ref _lastClient, Dependencies.Uptime());
                sampler ??= Task.Run(() => SampleOnDemand(shutdown.Token), CancellationToken.None);
                try
                {
                    var snapshot = Volatile.Read(ref _snapshot);
                    var bytes = Wire.Encode(snapshot);
                    if (bytes.Length > MaxFrame) bytes = Wire.Encode(Empty);
                    using var reply = CancellationTokenSource.CreateLinkedTokenSource(cancel);
                    reply.CancelAfter(250);
                    await pipe.WriteAsync(bytes, 0, bytes.Length, reply.Token);
                    await pipe.WriteAsync(Newline, 0, Newline.Length, reply.Token);
                    // The client reads then closes without sending a request body.
                    await Task.Delay(160, reply.Token);
                }
                catch (IOException) { }
                catch (OperationCanceledException) when (!cancel.IsCancellationRequested) { }
                finally { pipe.Disconnect(); }
            }
        }
        finally
        {
            shutdown.Cancel();
            if (sampler != null)
                try { await sampler; }
                catch (OperationCanceledException) when (shutdown.IsCancellationRequested) { }
        }
    }

    private static async Task SampleOnDemand(CancellationToken cancel)
    {
        SamplerProcess? worker = null;
        var generation = Volatile.Read(ref _powerGeneration);
        var retryAfter = 0L;
        try
        {
            while (!cancel.IsCancellationRequested)
            {
                var now = Dependencies.Uptime();
                var current = Volatile.Read(ref _powerGeneration);
                var last = Volatile.Read(ref _lastClient);
                if (current != generation || last == 0 || now - last > 5000)
                {
                    EndWorker(ref worker);
                    Volatile.Write(ref _snapshot, Empty);
                    if (current != generation) retryAfter = 0;
                    generation = current;
                }
                else if (now >= retryAfter)
                {
                    try
                    {
                        bool firstSample = worker is null;
                        worker ??= StartWorker();
                        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(cancel);
                        bounded.CancelAfter(firstSample ? 12000 : 4000);
                        await Dependencies.Wait(worker.Process.StandardInput.WriteLineAsync("sample"), bounded.Token);
                        var text = await ReadFrame(worker.Process.StandardOutput, bounded.Token);
                        var values = Wire.Decode<Dictionary<string, Reading>>(text);
                        if (values.Count > 15) throw new InvalidDataException();
                        if (generation == Volatile.Read(ref _powerGeneration))
                            Volatile.Write(ref _snapshot, new Snapshot(1, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(), values));
                    }
                    catch (Exception error) when (!cancel.IsCancellationRequested &&
                        error is IOException or OperationCanceledException or InvalidOperationException or SerializationException or System.ComponentModel.Win32Exception)
                    {
                        EndWorker(ref worker, graceful: false);
                        Volatile.Write(ref _snapshot, Empty);
                        retryAfter = Dependencies.Uptime() + 15000;
                    }
                }
                await Task.Delay(1000, cancel);
            }
        }
        finally { EndWorker(ref worker, graceful: false); }
    }

    private static async Task<string> ReadFrame(StreamReader reader, CancellationToken cancel)
    {
        char[] output = new char[MaxFrame];
        int used = 0;
        while (used < output.Length)
        {
            var read = reader.ReadAsync(output, used, output.Length - used);
            await Dependencies.Wait(read, cancel);
            int count = await read;
            if (count == 0) break;
            int end = Array.IndexOf(output, '\n', used, count);
            if (end >= 0)
                return new string(output, 0, end);
            used += count;
        }
        throw new InvalidDataException();
    }

    private static SamplerProcess StartWorker()
    {
        var setup = new ProcessStartInfo(Dependencies.Executable(), "--sensor-worker") {
            UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = AppContext.BaseDirectory,
            RedirectStandardInput = true, RedirectStandardOutput = true,
            RedirectStandardError = true,
        };
        // The SYSTEM process starts the same protected payload and supplies no caller-controlled arguments.
        var job = CreateJobObject(IntPtr.Zero, null);
        if (job.IsInvalid)
        {
            job.Dispose();
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        }
        Process? worker = null;
        try
        {
            var limits = new ExtendedLimits { Basic = new BasicLimits { Flags = 0x2000 } };
            if (!SetInformationJobObject(job, 9, ref limits, Marshal.SizeOf<ExtendedLimits>()))
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            worker = Process.Start(setup) ?? throw new InvalidOperationException();
            if (!AssignProcessToJobObject(job, worker.Handle))
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            worker.BeginErrorReadLine();
            return new(worker, job);
        }
        catch
        {
            job.Dispose();
            if (worker != null)
            {
                try { if (!worker.HasExited) worker.Kill(); }
                catch (InvalidOperationException) { }
                finally { worker.Dispose(); }
            }
            throw;
        }
    }

    private static void EndWorker(ref SamplerProcess? worker, bool graceful = true)
    {
        if (worker is not { } sampler) return;
        worker = null;
        using var process = sampler.Process;
        using var job = sampler.Job;
        if (process.HasExited) return;
        if (graceful)
        {
            try { process.StandardInput.Close(); } catch (IOException) { }
            if (process.WaitForExit(300)) return;
        }
        // Closing the job also terminates a collector stuck in a provider call.
        job.Dispose();
        process.WaitForExit(1000);
    }

    private static NamedPipeServerStream OpenPipe()
    {
        // SYSTEM is the owner. Network tokens are denied and local users receive read/synchronize only.
        const string sddl = "O:SYG:SYD:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)(A;;GR;;;BU)";
        if (!ConvertStringSecurityDescriptorToSecurityDescriptor(sddl, 1, out var descriptor, IntPtr.Zero))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        try
        {
            var attributes = new SecurityAttributes { Size = Marshal.SizeOf<SecurityAttributes>(), Descriptor = descriptor };
            // PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE, reject remote.
            var file = CreateNamedPipe(PipeName, 0x40080002, 8, 1, MaxFrame, 0, 200, ref attributes);
            if (file.IsInvalid)
            {
                file.Dispose();
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            }
            return new NamedPipeServerStream(PipeDirection.Out, isAsync: true, isConnected: false, file);
        }
        finally { LocalFree(descriptor); }
    }

    private static void SetState(uint state, uint accepted, uint checkpoint, uint waitHint, uint code = 0)
    {
        var status = new Status {
            Type = 0x10, State = state, Accepted = accepted, Checkpoint = checkpoint,
            WaitHint = waitHint, Win32ExitCode = code,
        };
        SetServiceStatus(_status, ref status);
    }

    private delegate void ServiceMain(int argc, IntPtr argv);
    private delegate uint ServiceHandler(uint code, uint eventType, IntPtr eventData, IntPtr context);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ServiceTableEntry { public string? Name; public ServiceMain? Main; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Status { public uint Type, State, Accepted, Win32ExitCode, ServiceExitCode, Checkpoint, WaitHint; }
    [StructLayout(LayoutKind.Sequential)]
    private struct SecurityAttributes { public int Size; public IntPtr Descriptor; public int Inherit; }

    [DllImport("advapi32.dll", EntryPoint = "StartServiceCtrlDispatcherW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool StartServiceCtrlDispatcher([In] ServiceTableEntry[] table);
    [DllImport("advapi32.dll", EntryPoint = "RegisterServiceCtrlHandlerExW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr RegisterServiceCtrlHandlerEx(string name, ServiceHandler handler, IntPtr context);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool SetServiceStatus(IntPtr handle, ref Status status);
    [DllImport("advapi32.dll", EntryPoint = "ConvertStringSecurityDescriptorToSecurityDescriptorW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(string sddl, uint version, out IntPtr descriptor, IntPtr size);
    [DllImport("kernel32.dll", EntryPoint = "CreateNamedPipeW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafePipeHandle CreateNamedPipe(string name, uint access, uint mode, uint instances, uint output, uint input, uint timeout, ref SecurityAttributes attributes);
    [DllImport("kernel32.dll")]
    private static extern IntPtr LocalFree(IntPtr handle);

    [DllImport("kernel32.dll", EntryPoint = "CreateJobObjectW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafeFileHandle CreateJobObject(IntPtr attributes, string? name);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetInformationJobObject(SafeFileHandle job, int type, ref ExtendedLimits limits, int length);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool AssignProcessToJobObject(SafeFileHandle job, IntPtr process);
    [StructLayout(LayoutKind.Sequential)]
    private struct BasicLimits {
        public long ProcessTime, JobTime;
        public uint Flags;
        public UIntPtr MinimumWorkingSet, MaximumWorkingSet;
        public uint ActiveProcesses;
        public UIntPtr Affinity;
        public uint Priority, Scheduling;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct IoCounters { public ulong Reads, Writes, Other, ReadBytes, WriteBytes, OtherBytes; }
    [StructLayout(LayoutKind.Sequential)]
    private struct ExtendedLimits {
        public BasicLimits Basic;
        public IoCounters Io;
        public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory;
    }
    private sealed class SamplerProcess(Process process, SafeFileHandle job)
    {
        internal Process Process { get; } = process;
        internal SafeFileHandle Job { get; } = job;
    }

    [DataContract]
    private sealed class Snapshot(int version, long sampledAt, Dictionary<string, Reading> values)
    {
        [DataMember(Name = "version", Order = 0)] internal int Version { get; private set; } = version;
        [DataMember(Name = "sampledAt", Order = 1)] internal long SampledAt { get; private set; } = sampledAt;
        [DataMember(Name = "values", Order = 2)] internal Dictionary<string, Reading> Values { get; private set; } = values;
    }

    private static bool SelfTest()
    {
        var readings = new Dictionary<string, Reading> { ["cpuFanSpeed"] = new(0, "lenovoWmi") };
        var line = Encoding.UTF8.GetString(Wire.Encode(readings));
        var decoded = Wire.Decode<Dictionary<string, Reading>>(line);
        return decoded["cpuFanSpeed"].Value == 0 && decoded["cpuFanSpeed"].Source == "lenovoWmi"
            && Encoding.UTF8.GetString(Wire.Encode(new Snapshot(1, 1234, readings))) ==
               "{\"version\":1,\"sampledAt\":1234,\"values\":{\"cpuFanSpeed\":{\"source\":\"lenovoWmi\",\"value\":0}}}";
    }
}
