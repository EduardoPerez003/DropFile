using System.Diagnostics;
using System.Runtime;
using System.Runtime.InteropServices;
using System.Windows.Threading;

namespace OrbitDrop.App;

/// <summary>
/// Keeps OrbitDrop's RAM low while it sits in the notification area.
/// When nothing is happening (no wheel, no job, no window) it compacts the managed heap and asks Windows
/// to move the process's unused pages out of the working set. Pages are loaded back on demand.
/// </summary>
internal sealed class MemoryTrimmer : IDisposable
{
    private readonly Func<bool> _isBusy;
    private readonly DispatcherTimer _timer;
    private bool _dirty = true;

    /// <param name="isBusy">True while the user is interacting or a job is running; trimming waits.</param>
    public MemoryTrimmer(Func<bool> isBusy, TimeSpan? interval = null)
    {
        _isBusy = isBusy;
        _timer = new DispatcherTimer(DispatcherPriority.ApplicationIdle) { Interval = interval ?? TimeSpan.FromSeconds(30) };
        _timer.Tick += (_, _) => { if (_dirty && !_isBusy()) { TrimNow(); _dirty = false; } else if (_isBusy()) _dirty = true; };
    }

    public void Start() => _timer.Start();

    /// <summary>Call after something that allocated a lot (a job finished, a window closed).</summary>
    public void MarkDirty() => _dirty = true;

    public void Dispose() => _timer.Stop();

    /// <summary>Compacts the heap and trims the working set. Safe to call at any time; cheap when idle.</summary>
    public static void TrimNow()
    {
        try
        {
            GCSettings.LargeObjectHeapCompactionMode = GCLargeObjectHeapCompactionMode.CompactOnce;
            GC.Collect(GC.MaxGeneration, GCCollectionMode.Aggressive, blocking: true, compacting: true);
            GC.WaitForPendingFinalizers();
            GC.Collect(GC.MaxGeneration, GCCollectionMode.Forced, blocking: true, compacting: true);
            using var self = Process.GetCurrentProcess();
            SetProcessWorkingSetSize(self.Handle, (nint)(-1), (nint)(-1));
        }
        catch
        {
            // Memory trimming is best effort; never let it disturb the app.
        }
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetProcessWorkingSetSize(nint process, nint minimum, nint maximum);
}
