using System.Diagnostics;
using System.Runtime.InteropServices;

internal static class Dependencies
{
    internal static string Executable()
    {
        using var process = Process.GetCurrentProcess();
        using var module = process.MainModule;
        return module?.FileName ?? throw new InvalidOperationException("Missing process image.");
    }

    internal static long Uptime() => unchecked((long)GetTickCount64());

    internal static async Task Wait(Task operation, CancellationToken cancel)
    {
        var interrupted = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        using (cancel.Register(() => interrupted.TrySetResult(true)))
        {
            if (await Task.WhenAny(operation, interrupted.Task) != operation)
            {
                _ = operation.ContinueWith(task => { _ = task.Exception; }, CancellationToken.None,
                    TaskContinuationOptions.OnlyOnFaulted | TaskContinuationOptions.ExecuteSynchronously,
                    TaskScheduler.Default);
                cancel.ThrowIfCancellationRequested();
            }
            await operation;
        }
    }

    [DllImport("kernel32.dll", ExactSpelling = true)]
    private static extern ulong GetTickCount64();
}
