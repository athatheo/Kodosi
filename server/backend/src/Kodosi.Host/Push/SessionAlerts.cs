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
    internal static readonly TimeSpan Delay = PeoplePresent.Grace;
    internal const int MostListed = 32;
    private static readonly TimeSpan Late = TimeSpan.FromHours(1);
    private static readonly TimeSpan Remembered = TimeSpan.FromDays(1);
    private readonly Lock sync = new();
    private readonly Dictionary<Guid, Waiting> waiting = [];
    private readonly PushedSessions pushed = new();
    private readonly PushRate rate = new();
    private readonly Dictionary<Guid, Guid> unconfirmed = [];
    private readonly HashSet<Guid> withdrawals = [];
    private readonly Dictionary<Guid, Dispatch?> queued = [];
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
            var push = pushed.Of(report.OwnerId, report.SessionId);
            if (push is not null && !Holds(status, push))
            {
                pushed.Forget(report.OwnerId, report.SessionId);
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
            && pushed.Of(ownerId, sessionId) is not { Status.State: "blocked" })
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
                    pushed.Erase(record.SessionId);
                    withdrawals.Add(record.OwnerId);
                    continue;
                }
                if (waiting.GetValueOrDefault(record.SessionId) is { } wait && Holds(wait.Status, push)) waiting.Remove(record.SessionId);
                if (pushed.Add(record.OwnerId, record.SessionId, push)) unconfirmed[record.SessionId] = record.OwnerId;
            }
            forgetsFrom = clock.GetUtcNow() + PeoplePresent.Lease;
        }
    }

    public Dictionary<Guid, PushRecord?> TakeUnsaved()
    {
        lock (sync) return pushed.TakeUnsaved();
    }

    public void SaveLater(IReadOnlyDictionary<Guid, PushRecord?> records)
    {
        lock (sync) pushed.SaveLater(records);
    }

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
                if (now - wait.Due >= Late || !directory.Away(wait.OwnerId))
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
            var missed = false;
            foreach (var alert in batch.Alerts)
            {
                if (batch.Reached.Contains(alert.SessionId))
                {
                    pushed.Save(owner, alert.SessionId);
                    rate.Sent(owner, batch.At, alert.Sound);
                    continue;
                }
                missed = true;
                pushed.Forget(owner, alert.SessionId);
                WaitAgain(owner, alert, batch);
            }
            if (missed && (batch.Withdraw || batch.Reached.Count > 0)) withdrawals.Add(owner);
        }
    }

    // No device took this alert. It goes out once more, or the newer thing does that the session waits with now.
    private void WaitAgain(Guid ownerId, PushAlert alert, Dispatch batch)
    {
        var id = alert.SessionId;
        var due = clock.GetUtcNow() + Delay;
        var cancelled = batch.Cancelled.Contains(id);
        if (!cancelled && !alert.Retried && batch.Retry.Contains(id) && waiting.Count < ConnectionDirectory.MaximumHostedSessions
            && Current(ownerId, id, alert.Status))
        {
            waiting.TryAdd(id, new Waiting(ownerId, alert.Status, due, "no device took the alert", Retried: true));
            return;
        }
        if (!directory.Away(ownerId) || directory.Live(id) is not (true, { Attention: true } live)) return;
        if (cancelled || (live.State == alert.Status.State && !SameStatus(live, alert.Status))) WaitIfBlocked(ownerId, id, live, due);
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
            var available = rate.Left(ownerId, now);
            var quiet = rate.Quiet(ownerId, now);
            foreach (var id in work.Sessions)
            {
                if (!waiting.TryGetValue(id, out var wait) || wait.OwnerId != ownerId || wait.Due > now) continue;
                waiting.Remove(id);
                if (capped || !hasDevices || now - wait.Due >= Late || !Current(ownerId, id, wait.Status)) continue;
                if (alerts.Count >= available)
                {
                    Capped(logger, ownerId, PushRate.MostEachHour);
                    capped = true;
                    continue;
                }
                var sound = !quiet && wait.Status.State == "blocked";
                quiet |= sound;
                Decided(logger, ownerId, id, wait.Status.State, sound, wait.Reason);
                pushed.Replace(ownerId, id, new Pushed(wait.Status, now));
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
                    || pushed.Of(notice.OwnerId, alert.SessionId) is null)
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
            if (wholeList)
                foreach (var session in notice.Pushed) affected.Add(session.SessionId);
            else affected.Add(alert.SessionId);
        }
    }

    private IEnumerable<KeyValuePair<Guid, Pushed>> Visible(Guid ownerId)
    {
        var sessions = pushed.Of(ownerId);
        var batch = queued.GetValueOrDefault(ownerId);
        if (batch is null || batch.Cancelled.Count == 0) return sessions;
        return sessions.Where(x => !batch.Cancelled.Contains(x.Key) || batch.Reached.Contains(x.Key));
    }

    private int Waits(Guid ownerId) => Visible(ownerId).Count(x => x.Value.Status.State == "blocked");

    private List<PushedSession> Listed(Guid ownerId) =>
        Visible(ownerId).OrderByDescending(x => x.Value.At).ThenByDescending(x => x.Value.Status.State == "blocked").ThenBy(x => x.Key)
            .Take(MostListed).Select(x => new PushedSession(x.Key, x.Value.Status)).ToList();

    private void ForgetOld(DateTimeOffset now)
    {
        if (now >= forgetsFrom)
        {
            ConfirmRestored();
            foreach (var (ownerId, sessionId, push) in pushed.All)
                if (now - push.At >= Remembered && !StillWaits(sessionId, push)) pushed.Forget(ownerId, sessionId);
        }
        rate.ForgetOld(now);
    }

    private void ConfirmRestored()
    {
        if (unconfirmed.Count == 0) return;
        foreach (var (sessionId, ownerId) in unconfirmed)
            if (directory.Live(sessionId) is (true, var status) && pushed.Of(ownerId, sessionId) is { } push && !Holds(status, push))
            {
                pushed.Forget(ownerId, sessionId);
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

    [LoggerMessage(Level = LogLevel.Information, Message = "Account {Account} gets a push for session {Session}, state {State}, sound {Sound}, because {Reason}")]
    private static partial void Decided(ILogger logger, Guid account, Guid session, string? state, bool sound, string reason);

    [LoggerMessage(Level = LogLevel.Information, Message = "Withdrew a push notification for account {Account}. Its list retains {Listed} sessions")]
    private static partial void Withdrawn(ILogger logger, Guid account, int listed);

    [LoggerMessage(Level = LogLevel.Information, Message = "Skipped a push notification for account {Account}. It reached the hourly limit of {Most}")]
    private static partial void Capped(ILogger logger, Guid account, int most);
}
