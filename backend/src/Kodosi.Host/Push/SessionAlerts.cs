using Kodosi.TerminalConnections;

namespace Kodosi.Push;

internal sealed record PushedSession(Guid SessionId, SessionStatus Status);

internal sealed record PushAlert(Guid SessionId, SessionStatus Status, bool Sound, int Waits);

internal sealed record PushNotice(Guid OwnerId, IReadOnlyList<PushedSession> Pushed, PushAlert? Alert = null, string? DeviceId = null)
{
    public bool Clears => Alert is null && Pushed.Count == 0;
}

internal sealed record PushRecord(Guid OwnerId, Guid SessionId, SessionStatus Status, DateTimeOffset At);

internal sealed partial class SessionAlerts(ConnectionDirectory directory, TimeProvider clock, ILogger<SessionAlerts> logger)
{
    // Also prevents a freshly started server from pushing before devices reconnect and report
    // presence.
    internal static readonly TimeSpan Delay = ConnectionDirectory.PresenceGrace;
    internal static readonly TimeSpan SoundSpacing = TimeSpan.FromSeconds(30);
    internal static readonly TimeSpan Hour = TimeSpan.FromHours(1);
    internal static readonly TimeSpan Remembered = TimeSpan.FromDays(1);
    internal const int MostEachHour = 120;
    internal const int MostListed = 32;
    internal const int MostRemembered = 65_536;
    private readonly Lock sync = new();
    private readonly Dictionary<Guid, Waiting> waiting = [];
    private readonly Dictionary<Guid, Dictionary<Guid, Pushed>> pushed = [];
    private readonly Dictionary<Guid, Queue<DateTimeOffset>> sent = [];
    private readonly Dictionary<Guid, DateTimeOffset> sounded = [];
    private readonly Dictionary<Guid, PushRecord?> unsaved = [];
    private readonly Dictionary<Guid, Guid> unconfirmed = [];
    private List<PushNotice> outbox = [];
    private int remembered;
    private DateTimeOffset forgetsFrom = DateTimeOffset.MinValue;

    public void Follow()
    {
        directory.Reported += Observe;
        directory.PersonAway += Away;
    }

    public void Unfollow()
    {
        directory.Reported -= Observe;
        directory.PersonAway -= Away;
    }

    private void Observe(SessionReport report)
    {
        var status = report.Status;
        lock (sync)
        {
            var waited = waiting.GetValueOrDefault(report.SessionId);
            waiting.Remove(report.SessionId);
            unconfirmed.Remove(report.SessionId);
            var push = pushed.GetValueOrDefault(report.OwnerId)?.GetValueOrDefault(report.SessionId);
            if (push is not null && !Holds(status, push))
            {
                Forget(report.OwnerId, report.SessionId);
                Withdraw(report.OwnerId);
                push = null;
            }
            if (status is { Attention: true } && push is null && waiting.Count < ConnectionDirectory.MaximumHostedSessions)
                waiting[report.SessionId] = waited is not null && waited.Status with { Helpers = null } == status with { Helpers = null }
                    ? waited with { Status = status }
                    : new Waiting(report.OwnerId, status, clock.GetUtcNow() + Delay, "its status waited while the person was away");
        }
    }

    private void Away(Guid ownerId)
    {
        lock (sync)
        {
            if (!directory.Away(ownerId)) return;
            var due = clock.GetUtcNow() + Delay;
            foreach (var (sessionId, status) in directory.WithAttention(ownerId))
                if (status.State == "blocked" && pushed.GetValueOrDefault(ownerId)?.GetValueOrDefault(sessionId) is not { Status.State: "blocked" })
                    waiting.TryAdd(sessionId, new Waiting(ownerId, status, due, "the person became away"));
        }
    }

    // Restores pre-restart push state while hosts reconnect. If a host already reported a state that
    // no longer matches a push, withdraw it immediately; otherwise defer verification until the
    // reconnect window elapses.
    public void Restore(IEnumerable<PushRecord> records)
    {
        lock (sync)
        {
            HashSet<Guid> changed = [];
            foreach (var record in records)
            {
                var push = new Pushed(record.Status, record.At);
                if (directory.Live(record.SessionId) is (true, { } reported) && !Holds(reported, push))
                {
                    unsaved[record.SessionId] = null;
                    changed.Add(record.OwnerId);
                    continue;
                }
                if (waiting.GetValueOrDefault(record.SessionId) is { } wait && Holds(wait.Status, push)) waiting.Remove(record.SessionId);
                if (!pushed.TryGetValue(record.OwnerId, out var sessions)) pushed[record.OwnerId] = sessions = [];
                if (!sessions.TryAdd(record.SessionId, push)) continue;
                remembered++;
                unconfirmed[record.SessionId] = record.OwnerId;
            }
            foreach (var ownerId in changed) Withdraw(ownerId);
            forgetsFrom = clock.GetUtcNow() + ConnectionDirectory.PresenceLease;
        }
    }

    public Dictionary<Guid, PushRecord?> TakeUnsaved()
    {
        lock (sync)
        {
            Dictionary<Guid, PushRecord?> taken = new(unsaved);
            unsaved.Clear();
            return taken;
        }
    }

    public void SaveLater(IReadOnlyDictionary<Guid, PushRecord?> records)
    {
        lock (sync)
            foreach (var (sessionId, record) in records) unsaved.TryAdd(sessionId, record);
    }

    public List<PushNotice> Take()
    {
        lock (sync)
        {
            var now = clock.GetUtcNow();
            foreach (var (sessionId, wait) in waiting.Where(x => x.Value.Due <= now).ToArray())
            {
                waiting.Remove(sessionId);
                if (directory.Live(sessionId) == (true, wait.Status) && directory.Away(wait.OwnerId)) Send(sessionId, wait.OwnerId, wait.Status, now, wait.Reason);
            }
            ForgetOld(now);
            var taken = outbox;
            outbox = [];
            return [.. taken.Where((notice, index) => notice.Alert is not null || !taken.Skip(index + 1).Any(later => later.OwnerId == notice.OwnerId))];
        }
    }

    public IReadOnlyList<PushedSession> PushedOf(Guid ownerId)
    {
        lock (sync) return Listed(ownerId);
    }

    private void Send(Guid sessionId, Guid ownerId, SessionStatus status, DateTimeOffset now, string reason)
    {
        if (!Allow(ownerId, now))
        {
            Capped(logger, ownerId, MostEachHour);
            return;
        }
        var sound = status.State == "blocked" && (!sounded.TryGetValue(ownerId, out var last) || now - last >= SoundSpacing);
        if (sound) sounded[ownerId] = now;
        Decided(logger, ownerId, sessionId, status.State, sound, reason);
        Remember(ownerId, sessionId, new Pushed(status, now));
        outbox.Add(new PushNotice(ownerId, Listed(ownerId), new PushAlert(sessionId, status, sound, Waits(ownerId))));
    }

    private bool Allow(Guid ownerId, DateTimeOffset now)
    {
        if (!sent.TryGetValue(ownerId, out var times)) sent[ownerId] = times = new Queue<DateTimeOffset>();
        while (times.TryPeek(out var oldest) && now - oldest >= Hour) times.Dequeue();
        if (times.Count >= MostEachHour) return false;
        times.Enqueue(now);
        return true;
    }

    private int Waits(Guid ownerId) => pushed.GetValueOrDefault(ownerId)?.Values.Count(push => push.Status.State == "blocked") ?? 0;

    private List<PushedSession> Listed(Guid ownerId) =>
        pushed.TryGetValue(ownerId, out var sessions)
            ? sessions.OrderByDescending(x => x.Value.At).ThenBy(x => x.Key).Take(MostListed)
                .Select(x => new PushedSession(x.Key, x.Value.Status)).ToList()
            : [];

    private void Remember(Guid ownerId, Guid sessionId, Pushed push)
    {
        if (!pushed.TryGetValue(ownerId, out var sessions)) pushed[ownerId] = sessions = [];
        if (sessions.TryAdd(sessionId, push)) remembered++;
        else sessions[sessionId] = push;
        unsaved[sessionId] = new PushRecord(ownerId, sessionId, push.Status, push.At);
        if (remembered <= MostRemembered) return;
        var oldest = pushed.SelectMany(owner => owner.Value.Select(session => (Owner: owner.Key, Session: session.Key, session.Value.At)))
            .MinBy(x => x.At);
        Forget(oldest.Owner, oldest.Session);
    }

    private void Forget(Guid ownerId, Guid sessionId)
    {
        if (!pushed.TryGetValue(ownerId, out var sessions) || !sessions.Remove(sessionId)) return;
        unsaved[sessionId] = null;
        remembered--;
        if (sessions.Count == 0) pushed.Remove(ownerId);
    }

    private void ForgetOld(DateTimeOffset now)
    {
        // Wait for hosts to reconnect after startup before expiring or withdrawing restored pushes.
        if (now >= forgetsFrom)
        {
            ConfirmRestored();
            var old = pushed.SelectMany(owner => owner.Value
                    .Where(session => now - session.Value.At >= Remembered && !StillWaits(session.Key, session.Value))
                    .Select(session => (owner.Key, session.Key)))
                .ToList();
            foreach (var (ownerId, sessionId) in old) Forget(ownerId, sessionId);
        }
        foreach (var (ownerId, times) in sent.ToArray())
        {
            while (times.TryPeek(out var oldest) && now - oldest >= Hour) times.Dequeue();
            if (times.Count == 0) sent.Remove(ownerId);
        }
        foreach (var (ownerId, at) in sounded.ToArray())
            if (now - at >= SoundSpacing) sounded.Remove(ownerId);
    }

    private void ConfirmRestored()
    {
        if (unconfirmed.Count == 0) return;
        HashSet<Guid> changed = [];
        foreach (var (sessionId, ownerId) in unconfirmed)
            if (directory.Live(sessionId) is (true, var status) && pushed.GetValueOrDefault(ownerId)?.GetValueOrDefault(sessionId) is { } push && !Holds(status, push))
            {
                Forget(ownerId, sessionId);
                changed.Add(ownerId);
            }
        unconfirmed.Clear();
        foreach (var ownerId in changed) Withdraw(ownerId);
    }

    private void Withdraw(Guid ownerId)
    {
        var listed = Listed(ownerId);
        Withdrawn(logger, ownerId, listed.Count);
        outbox.Add(new PushNotice(ownerId, listed));
    }

    private bool StillWaits(Guid sessionId, Pushed push) =>
        directory.Live(sessionId) is (true, { } status) && Holds(status, push);

    private static bool Holds(SessionStatus? status, Pushed push) => status is { Attention: true } && status.State == push.Status.State;

    private sealed record Waiting(Guid OwnerId, SessionStatus Status, DateTimeOffset Due, string Reason);

    private sealed record Pushed(SessionStatus Status, DateTimeOffset At);

    [LoggerMessage(Level = LogLevel.Information, Message = "Account {Account} gets a push for session {Session}, state {State}, sound {Sound}, because {Reason}")]
    private static partial void Decided(ILogger logger, Guid account, Guid session, string? state, bool sound, string reason);

    [LoggerMessage(Level = LogLevel.Information, Message = "Account {Account} has a push taken back, and {Listed} sessions stay in its list")]
    private static partial void Withdrawn(ILogger logger, Guid account, int listed);

    [LoggerMessage(Level = LogLevel.Information, Message = "A push notification of account {Account} was dropped, because it had {Most} in the last hour")]
    private static partial void Capped(ILogger logger, Guid account, int most);
}
