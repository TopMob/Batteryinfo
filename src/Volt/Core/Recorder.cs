namespace Volt.Core;

/// Timer and Windows power notifications share one serialized sampler.
/// Late callbacks skip elapsed periods instead of writing invented samples.
internal sealed class Recorder : IDisposable
{
    private readonly object gate = new();
    private readonly SamplingPlan plan;
    private readonly Func<Reading> read;
    private readonly Action<Reading> save;
    private readonly Timer timer;
    private bool stopped;
    private bool suspended = true;
    private long lastResume;

    public event Action<Reading?, Exception?>? Updated;
    public event Action<Reading>? Preview;

    public Recorder(Action<Reading> save, Func<Reading>? read = null, TimeSpan? interval = null)
    {
        this.save = save;
        this.read = read ?? BatteryReader.Read;
        long ms = (long)(interval ?? TimeSpan.FromMinutes(1)).TotalMilliseconds;
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(ms);
        plan = new SamplingPlan(ms);
        timer = new Timer(Tick);
    }

    private void Arm() => timer.Change(Math.Max(0, plan.Due - Environment.TickCount64), Timeout.Infinite);

    public void Start()
    {
        lock (gate)
        {
            long now = Environment.TickCount64;
            if (stopped || !suspended && now - lastResume < 5000) return;
            suspended = false;
            lastResume = now;
            plan.Reset(now);
            Arm();
        }
    }

    public void PowerChanged()
    {
        lock (gate)
        {
            if (stopped || suspended) return;
            long oldDue = plan.Due;
            plan.Signal(Environment.TickCount64);
            if (plan.Due != oldDue) Arm();
        }
    }

    public void Suspend()
    {
        lock (gate)
        {
            if (stopped) return;
            suspended = true;
            timer.Change(Timeout.Infinite, Timeout.Infinite);
        }
    }

    private void Tick(object? _)
    {
        lock (gate)
        {
            if (stopped || suspended) return;
            long now = Environment.TickCount64;
            if (now < plan.Due)
            {
                Arm();
                return;
            }
            Reading reading;
            bool write;
            try
            {
                (reading, write) = plan.Observe(now, read());
                if (write) save(reading);
            }
            catch (Exception ex)
            {
                plan.Failed(Environment.TickCount64);
                Arm();
                Updated?.Invoke(null, ex);
                return;
            }
            Arm();
            if (write) Updated?.Invoke(reading, null);
            else Preview?.Invoke(reading);
        }
    }

    public void Clear(Action clear)
    {
        lock (gate)
        {
            if (stopped) return;
            clear();
            plan.Reset(Environment.TickCount64, delayFirst: true);
            if (!suspended) Arm();
        }
    }

    public void Dispose()
    {
        lock (gate)
        {
            stopped = true;
            timer.Dispose();
        }
    }
}
