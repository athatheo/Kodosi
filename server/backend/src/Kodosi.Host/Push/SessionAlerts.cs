using Kodosi.TerminalConnections;

namespace Kodosi.Push;

internal sealed record PushedSession(Guid SessionId, SessionStatus Status);

internal sealed record PushAlert(Guid SessionId, SessionStatus Status, bool Sound, int Waits, bool Retried = false);

internal sealed record PushWork(Guid OwnerId, List<Guid> Sessions, string? DeviceId = null);

internal sealed record PushNotice(Guid OwnerId, IReadOnlyList<PushedSession> Pushed, PushAlert? Alert = null)
{
    public bool Clears => Alert is null && Pushed.Count == 0;
}

internal sealed record PushRecord(Guid OwnerId, Guid SessionId, SessionStatus Status, DateTimeOffset At);

internal sealed partial class SessionAlerts(ConnectionDirectory directory, TimeProvider clock, ILogger<SessionAlerts> logger)
{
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
    private readonly HashSet<Guid> withdrawals = [];
    private readonly Dictionary<Guid, Dispatch?> queued = [];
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
            waiting.Remove(report.SessionId, out var waited);
            unconfirmed.Remove(report.SessionId);
            var push = pushed.GetValueOrDefault(report.OwnerId)?.GetValueOrDefault(report.SessionId);
            if (push is not null && !Holds(status, push))
            {
                Forget(report.OwnerId, report.SessionId);
                withdrawals.Add(report.OwnerId);
                push = null;
            }
            if (status is { Attention: true } && push is null && waiting.Count < ConnectionDirectory.MaximumHostedSessions)
                waiting[report.SessionId] = waited is not null && waited.OwnerId == report.OwnerId && SameStatus(waited.Status, status)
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
                WaitIfBlocked(ownerId, sessionId, status, due);
        }
    }

    private void WaitIfBlocked(Guid ownerId, Guid sessionId, SessionStatus status, DateTimeOffset due)
    {
        if (waiting.Count < ConnectionDirectory.MaximumHostedSessions && status.State == "blocked"
            && pushed.GetValueOrDefault(ownerId)?.GetValueOrDefault(sessionId) is not { Status.State: "blocked" })
            waiting.TryAdd(sessionId, new Waiting(ownerId, status, due, "the person became away"));
    }

    public void Restore(IEnumerable<PushRecord> records)
    {
        lock (sync)
        {
            foreach (var record in records)
            {
                var push = new Pushed(record.Status, record.At);
                if (directory.Live(record.SessionId) is (true, { } reported) && !Holds(reported, push))
                {
                    unsaved[record.SessionId] = null;
                    withdrawals.Add(record.OwnerId);
                    continue;
                }
                if (waiting.GetValueOrDefault(record.SessionId) is { } wait && Holds(wait.Status, push)) waiting.Remove(record.SessionId);
                if (!pushed.TryGetValue(record.OwnerId, out var sessions)) pushed[record.OwnerId] = sessions = [];
                if (!sessions.TryAdd(record.SessionId, push)) continue;
                remembered++;
                unconfirmed[record.SessionId] = record.OwnerId;
            }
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

    // Only queue a wake-up. Until a worker is ready to send, a report can replace or cancel the wait.
    public void QueueDue(Func<PushWork, bool> enqueue)
    {
        lock (sync)
        {
            var now = clock.GetUtcNow();
            ForgetOld(now);
            Dictionary<Guid, List<Guid>> due = [];
            foreach (var ownerId in withdrawals)
                if (!queued.ContainsKey(ownerId)) due[ownerId] = [];
            foreach (var (sessionId, wait) in waiting)
            {
                if (wait.Due > now) continue;
                if (now - wait.Due >= Hour || !directory.Away(wait.OwnerId))
                {
                    waiting.Remove(sessionId);
                    continue;
                }
                if (queued.ContainsKey(wait.OwnerId)) continue;
                if (!due.TryGetValue(wait.OwnerId, out var sessions)) due[wait.OwnerId] = sessions = [];
                sessions.Add(sessionId);
            }
            foreach (var (ownerId, sessions) in due)
            {
                var batch = sessions.Count < 2 ? sessions : sessions.OrderBy(id => Priority(waiting[id])).Take(MostListed).ToList();
                if (enqueue(new PushWork(ownerId, batch))) queued.Add(ownerId, null);
            }
        }
    }

    private static (int Rank, DateTimeOffset Due) Priority(Waiting wait) =>
        (wait.Status.State switch { "blocked" => 0, "error" => 1, _ => 2 }, wait.Due);

    public void Finish(PushWork work)
    {
        if (work.DeviceId is not null) return;
        var owner = work.OwnerId;
        lock (sync)
        {
            if (!queued.Remove(owner, out var batch) || batch is null) return;
            // One owner has at most one active batch. Settle across all
            // devices before undoing an alert or spending its sound slot.
            var removed = false;
            foreach (var alert in batch.Alerts)
            {
                var id = alert.SessionId;
                if (!batch.Reached.Contains(id))
                {
                    Forget(owner, id);
                    if (batch.Cancelled.Contains(id))
                    {
                        // Away may have run while the provisional alert still masked this session.
                        if (directory.Away(owner) && directory.Live(id) is (true, { Attention: true } status))
                            WaitIfBlocked(owner, id, status, clock.GetUtcNow() + Delay);
                    }
                    else if (!alert.Retried && batch.Retry.Contains(id) && waiting.Count < ConnectionDirectory.MaximumHostedSessions
                             && Current(owner, id, alert.Status))
                        waiting.TryAdd(id, new Waiting(owner, alert.Status, clock.GetUtcNow() + Delay, "no device took the alert", Retried: true));
                    else if (directory.Away(owner) && directory.Live(id) is (true, { Attention: true } live)
                             && live.State == alert.Status.State && !SameStatus(live, alert.Status))
                        WaitIfBlocked(owner, id, live, clock.GetUtcNow() + Delay);
                    removed = true;
                    continue;
                }
                if (pushed.GetValueOrDefault(owner)?.GetValueOrDefault(id) is { } push)
                    unsaved[id] = new PushRecord(owner, id, push.Status, push.At);
                if (!sent.TryGetValue(owner, out var times)) sent[owner] = times = new Queue<DateTimeOffset>();
                times.Enqueue(batch.At);
                if (alert.Sound) sounded[owner] = batch.At;
            }
            if (removed && (batch.Withdraw || batch.Reached.Count > 0)) withdrawals.Add(owner);
        }
    }

    public List<PushNotice> Take(PushWork work, bool hasDevices)
    {
        lock (sync)
        {
            var ownerId = work.OwnerId;
            if (work.DeviceId is not null) return [new PushNotice(ownerId, Listed(ownerId))];
            var now = clock.GetUtcNow();
            var withdraw = withdrawals.Remove(ownerId);
            List<PushAlert> alerts = [];
            var capped = false;
            var available = Available(ownerId, now);
            var quiet = sounded.TryGetValue(ownerId, out var last) && now - last < SoundSpacing;
            foreach (var id in work.Sessions)
            {
                if (!waiting.TryGetValue(id, out var wait) || wait.OwnerId != ownerId || wait.Due > now) continue;
                waiting.Remove(id);
                if (capped || !hasDevices || now - wait.Due >= Hour || !Current(ownerId, id, wait.Status)) continue;
                if (alerts.Count >= available)
                {
                    Capped(logger, ownerId, MostEachHour);
                    capped = true;
                    continue;
                }
                var sound = !quiet && wait.Status.State == "blocked";
                quiet |= sound;
                Decided(logger, ownerId, id, wait.Status.State, sound, wait.Reason);
                Remember(ownerId, id, new Pushed(wait.Status, now));
                alerts.Add(new PushAlert(id, wait.Status, sound, 0, wait.Retried));
            }
            if (alerts.Count == 0 && !withdraw) return [];
            var listed = Listed(ownerId);
            if (withdraw) Withdrawn(logger, ownerId, listed.Count);
            if (alerts.Count == 0) return [new PushNotice(ownerId, listed)];
            queued[ownerId] = new Dispatch(now, alerts, withdraw);
            var waits = Waits(ownerId);
            return [.. alerts.Select(alert => new PushNotice(ownerId, listed, alert with { Waits = waits }))];
        }
    }

    public PushNotice? Current(PushNotice notice)
    {
        lock (sync)
        {
            var batch = queued.GetValueOrDefault(notice.OwnerId);
            if (notice.Alert is { } alert)
            {
                if (batch?.Cancelled.Contains(alert.SessionId) == true) return null;
                if (!Current(notice.OwnerId, alert.SessionId, alert.Status)
                    || pushed.GetValueOrDefault(notice.OwnerId)?.ContainsKey(alert.SessionId) != true)
                {
                    batch?.Cancelled.Add(alert.SessionId);
                    return null;
                }
            }
            if (!withdrawals.Contains(notice.OwnerId) && batch?.Cancelled.Count is not > 0) return notice;
            return notice with
            {
                Pushed = Listed(notice.OwnerId),
                Alert = notice.Alert is { } current ? current with { Waits = Waits(notice.OwnerId) } : null,
            };
        }
    }

    private bool Current(Guid ownerId, Guid sessionId, SessionStatus expected) =>
        directory.Live(sessionId) is (true, { } status) && SameStatus(status, expected) && directory.Away(ownerId);

    private static bool SameStatus(SessionStatus status, SessionStatus expected) =>
        status == expected || status with { Helpers = expected.Helpers } == expected;

    public void RecordDelivery(PushNotice notice, Delivered outcome, bool wholeList)
    {
        if (notice.Alert is not { } alert || outcome is Delivered.Gone or Delivered.Refused) return;
        lock (sync)
        {
            if (queued.GetValueOrDefault(notice.OwnerId) is not { } batch) return;
            var affected = outcome == Delivered.Retry ? batch.Retry : batch.Reached;
            // FCM delivers the entire group. APNs displays one session.
            if (wholeList)
                foreach (var session in notice.Pushed) affected.Add(session.SessionId);
            else affected.Add(alert.SessionId);
        }
    }

    private int Available(Guid ownerId, DateTimeOffset now)
    {
        if (!sent.TryGetValue(ownerId, out var times)) return MostEachHour;
        while (times.TryPeek(out var oldest) && now - oldest >= Hour) times.Dequeue();
        return MostEachHour - times.Count;
    }

    private IEnumerable<KeyValuePair<Guid, Pushed>> Visible(Guid ownerId)
    {
        if (!pushed.TryGetValue(ownerId, out var sessions)) return [];
        var batch = queued.GetValueOrDefault(ownerId);
        if (batch is null || batch.Cancelled.Count == 0) return sessions;
        return sessions.Where(x => !batch.Cancelled.Contains(x.Key) || batch.Reached.Contains(x.Key));
    }

    private int Waits(Guid ownerId) => Visible(ownerId).Count(x => x.Value.Status.State == "blocked");

    private List<PushedSession> Listed(Guid ownerId) =>
        Visible(ownerId).OrderByDescending(x => x.Value.At).ThenByDescending(x => x.Value.Status.State == "blocked").ThenBy(x => x.Key)
            .Take(MostListed).Select(x => new PushedSession(x.Key, x.Value.Status)).ToList();

    private void Remember(Guid ownerId, Guid sessionId, Pushed push)
    {
        if (!pushed.TryGetValue(ownerId, out var sessions)) pushed[ownerId] = sessions = [];
        if (sessions.TryAdd(sessionId, push)) remembered++;
        else sessions[sessionId] = push;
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
        foreach (var (sessionId, ownerId) in unconfirmed)
            if (directory.Live(sessionId) is (true, var status) && pushed.GetValueOrDefault(ownerId)?.GetValueOrDefault(sessionId) is { } push && !Holds(status, push))
            {
                Forget(ownerId, sessionId);
                withdrawals.Add(ownerId);
            }
        unconfirmed.Clear();
    }

    private bool StillWaits(Guid sessionId, Pushed push) =>
        directory.Live(sessionId) is (true, { } status) && Holds(status, push);

    private static bool Holds(SessionStatus? status, Pushed push) => status is { Attention: true } && status.State == push.Status.State;

    private sealed record Dispatch(DateTimeOffset At, List<PushAlert> Alerts, bool Withdraw)
    {
        public HashSet<Guid> Cancelled { get; } = [];
        public HashSet<Guid> Reached { get; } = [];
        public HashSet<Guid> Retry { get; } = [];
    }

    private sealed record Waiting(Guid OwnerId, SessionStatus Status, DateTimeOffset Due, string Reason, bool Retried = false);

    private sealed record Pushed(SessionStatus Status, DateTimeOffset At);

    [LoggerMessage(Level = LogLevel.Information, Message = "Account {Account} gets a push for session {Session}, state {State}, sound {Sound}, because {Reason}")]
    private static partial void Decided(ILogger logger, Guid account, Guid session, string? state, bool sound, string reason);

    [LoggerMessage(Level = LogLevel.Information, Message = "Account {Account} has a push taken back, and {Listed} sessions stay in its list")]
    private static partial void Withdrawn(ILogger logger, Guid account, int listed);

    [LoggerMessage(Level = LogLevel.Information, Message = "A push notification of account {Account} was dropped, because it had {Most} in the last hour")]
    private static partial void Capped(ILogger logger, Guid account, int most);
}
