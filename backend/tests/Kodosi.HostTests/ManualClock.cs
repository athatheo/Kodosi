namespace Kodosi.HostTests;

internal sealed class ManualClock : TimeProvider
{
    private readonly Lock sync = new();
    private readonly HashSet<Timer> timers = [];
    private DateTimeOffset now = DateTimeOffset.UtcNow;
    private long timestamp = DateTimeOffset.UtcNow.UtcTicks;

    public override long TimestampFrequency => TimeSpan.TicksPerSecond;
    public override DateTimeOffset GetUtcNow() { lock (sync) return now; }
    public override long GetTimestamp() { lock (sync) return timestamp; }
    public bool Awaited { get { lock (sync) return timers.Any(timer => timer.Due != long.MaxValue); } }

    public override ITimer CreateTimer(TimerCallback callback, object? state, TimeSpan dueTime, TimeSpan period)
    {
        var timer = new Timer(this, callback, state);
        lock (sync) timers.Add(timer);
        timer.Change(dueTime, period);
        return timer;
    }

    public void Advance(TimeSpan duration)
    {
        Timer[] due;
        lock (sync)
        {
            now += duration;
            if (duration > TimeSpan.Zero) timestamp += duration.Ticks;
            due = [.. timers.Where(timer => timer.Due <= timestamp).OrderBy(timer => timer.Due)];
            foreach (var timer in due) timer.Due = timer.Period > TimeSpan.Zero ? timestamp + timer.Period.Ticks : long.MaxValue;
        }
        foreach (var timer in due) timer.Fire();
    }

    private sealed class Timer(ManualClock clock, TimerCallback callback, object? state) : ITimer
    {
        public long Due { get; set; } = long.MaxValue;
        public TimeSpan Period { get; private set; }

        public bool Change(TimeSpan dueTime, TimeSpan period)
        {
            lock (clock.sync)
            {
                if (!clock.timers.Contains(this)) return false;
                Due = dueTime == Timeout.InfiniteTimeSpan ? long.MaxValue : clock.timestamp + dueTime.Ticks;
                Period = period;
            }
            if (dueTime == TimeSpan.Zero) ThreadPool.QueueUserWorkItem(_ => clock.Advance(TimeSpan.Zero));
            return true;
        }

        public void Fire() => callback(state);
        public void Dispose() { lock (clock.sync) clock.timers.Remove(this); }
        public ValueTask DisposeAsync() { Dispose(); return ValueTask.CompletedTask; }
    }
}
