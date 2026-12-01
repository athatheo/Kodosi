using Kodosi.Data;
using Kodosi.Push;
using Kodosi.TerminalConnections;
using Microsoft.Extensions.Logging.Abstractions;
using Xunit;

namespace Kodosi.HostTests;

public sealed class SessionAlertTests
{
    private readonly ManualClock clock = new();
    private ConnectionDirectory directory;
    private SessionAlerts alerts;
    private readonly Guid owner = Guid.CreateVersion7();

    public SessionAlertTests()
    {
        directory = new ConnectionDirectory(clock);
        alerts = new SessionAlerts(directory, clock, NullLogger<SessionAlerts>.Instance);
        alerts.Follow();
    }

    private DeviceConnection Connect(string device, bool hosts = false)
    {
        var connection = new DeviceConnection(new FakeSocket(), owner, device, directory.Relays, clock, hosts);
        directory.Register(connection);
        directory.Ready(connection);
        return connection;
    }

    private Session Hosted(DeviceConnection host, Session? session = null)
    {
        session ??= new Session { Id = Guid.CreateVersion7(), IncarnationId = Guid.CreateVersion7() };
        directory.Host(host, session);
        return session;
    }

    private void Report(DeviceConnection host, Session session, string state, bool attention = true, string? kind = null) =>
        directory.Share(host, session.Id, session.IncarnationId, new SessionStatus("claude", state, kind, 1, attention ? true : null));

    private List<PushNotice> After(TimeSpan time)
    {
        clock.Advance(time);
        return alerts.Take();
    }

    private static PushAlert Alert(List<PushNotice> notices) => Assert.Single(notices).Alert!;

    private List<PushRecord> Restart()
    {
        var saved = alerts.TakeUnsaved().Values.OfType<PushRecord>().ToList();
        alerts.Unfollow();
        directory = new ConnectionDirectory(clock);
        alerts = new SessionAlerts(directory, clock, NullLogger<SessionAlerts>.Instance);
        alerts.Follow();
        return saved;
    }

    private static Guid[] Withdrawn(List<PushNotice> notices)
    {
        var notice = Assert.Single(notices);
        Assert.Null(notice.Alert);
        return [.. notice.Pushed.Select(x => x.SessionId)];
    }

    [Fact]
    public async Task AStatusThatTheOwnerDidNotSeeIsPushedThirtySecondsLaterOnlyWhileTheOwnerIsAway()
    {
        await using var computer = Connect("computer", hosts: true);
        var session = Hosted(computer);
        directory.Present(computer, Presence.Kodosi);
        Report(computer, session, "done");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Present(computer, Presence.Here);
        Report(computer, session, "error");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Present(computer, Presence.Away);
        Report(computer, session, "done");
        clock.Advance(SessionAlerts.Delay - TimeSpan.FromSeconds(1));
        directory.Present(computer, Presence.Here);
        Assert.Empty(After(TimeSpan.FromSeconds(1)));
        directory.Present(computer, Presence.Away);
        Assert.Empty(After(SessionAlerts.Delay));

        Report(computer, session, "blocked", kind: "permission");
        Assert.Empty(After(SessionAlerts.Delay - TimeSpan.FromSeconds(1)));
        Report(computer, session, "blocked", kind: "question");
        Assert.Empty(After(TimeSpan.FromSeconds(1)));
        var notice = Assert.Single(After(SessionAlerts.Delay));
        Assert.Equal(owner, notice.OwnerId);
        Assert.Equal(new PushAlert(session.Id, new SessionStatus("claude", "blocked", "question", 1, true), Sound: true, Waits: 1), notice.Alert);
        Assert.Equal([session.Id], notice.Pushed.Select(x => x.SessionId));
        Assert.Empty(After(SessionAlerts.Delay));
    }

    [Fact]
    public async Task AChangeOfOnlyTheHelpersKeepsTheWaitOfAPushAndThePushHasTheNewestStatus()
    {
        await using var computer = Connect("computer", hosts: true);
        var session = Hosted(computer);
        directory.Present(computer, Presence.Away);
        Report(computer, session, "done");
        clock.Advance(SessionAlerts.Delay - TimeSpan.FromSeconds(1));
        var helping = new SessionStatus("claude", "done", null, 1, true, Helpers: 2);
        directory.Share(computer, session.Id, session.IncarnationId, helping);
        Assert.Equal(helping, Alert(After(TimeSpan.FromSeconds(1))).Status);
    }

    [Fact]
    public async Task AWaitThatTheOwnerDidNotSeeIsPushedThirtySecondsAfterTheOwnerLeavesUnlessTheOwnerComesBack()
    {
        await using var computer = Connect("computer", hosts: true);
        var waiting = Hosted(computer); var seen = Hosted(computer); var finished = Hosted(computer); var fresh = Hosted(computer);
        directory.Present(computer, Presence.Kodosi);
        Report(computer, waiting, "blocked", kind: "permission");
        Report(computer, seen, "blocked", attention: false);
        Report(computer, finished, "done");
        Assert.Empty(After(SessionAlerts.Delay));
        Report(computer, fresh, "blocked");
        clock.Advance(TimeSpan.FromSeconds(20));

        directory.Present(computer, Presence.Away);
        Assert.Empty(alerts.Take());
        Assert.Equal(fresh.Id, Alert(After(SessionAlerts.Delay - TimeSpan.FromSeconds(20))).SessionId);
        Assert.Empty(After(TimeSpan.FromSeconds(19)));
        Assert.Equal(new PushAlert(waiting.Id, new SessionStatus("claude", "blocked", "permission", 1, true), Sound: false, Waits: 2),
            Alert(After(TimeSpan.FromSeconds(1))));

        var other = Hosted(computer);
        directory.Present(computer, Presence.Kodosi);
        Report(computer, other, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Present(computer, Presence.Away);
        clock.Advance(SessionAlerts.Delay - TimeSpan.FromSeconds(1));
        directory.Present(computer, Presence.Here);
        Assert.Empty(After(TimeSpan.FromSeconds(1)));
    }

    [Fact]
    public async Task ADeviceIsAwayWhenItDoesNotRenewItsPresenceOrThirtySecondsAfterItsConnectionEnds()
    {
        await using var computer = Connect("computer", hosts: true);
        var phone = Connect("phone");
        var first = Hosted(computer);
        directory.Present(phone, Presence.Kodosi);
        Report(computer, first, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        clock.Advance(ConnectionDirectory.PresenceLease - SessionAlerts.Delay - TimeSpan.FromSeconds(1));
        directory.ExpirePresence();
        clock.Advance(TimeSpan.FromSeconds(1));
        directory.ExpirePresence();
        Assert.Empty(After(SessionAlerts.Delay - TimeSpan.FromSeconds(1)));
        Assert.Equal(first.Id, Alert(After(TimeSpan.FromSeconds(1))).SessionId);

        directory.Present(phone, Presence.Kodosi);
        var second = Hosted(computer);
        Report(computer, second, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Remove(phone);
        await phone.DisposeAsync();
        clock.Advance(ConnectionDirectory.PresenceGrace - TimeSpan.FromSeconds(1));
        directory.ExpirePresence();
        clock.Advance(TimeSpan.FromSeconds(1));
        directory.ExpirePresence();
        Assert.Empty(After(SessionAlerts.Delay - TimeSpan.FromSeconds(1)));
        var notice = Assert.Single(After(TimeSpan.FromSeconds(1)));
        Assert.Equal(second.Id, notice.Alert!.SessionId);
        Assert.Equal([second.Id, first.Id], notice.Pushed.Select(x => x.SessionId));
    }

    [Fact]
    public async Task ADeviceThatConnectsAgainWithinThirtySecondsKeepsItsStateUntilItsLeaseEnds()
    {
        await using var computer = Connect("computer", hosts: true);
        var phone = Connect("phone");
        var session = Hosted(computer);
        directory.Present(phone, Presence.Kodosi);
        var lease = clock.GetUtcNow() + ConnectionDirectory.PresenceLease;
        Report(computer, session, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Remove(phone);
        await phone.DisposeAsync();
        clock.Advance(ConnectionDirectory.PresenceGrace - TimeSpan.FromSeconds(1));
        await using var again = Connect("phone");
        clock.Advance(ConnectionDirectory.PresenceGrace);
        directory.ExpirePresence();
        clock.Advance(lease - TimeSpan.FromSeconds(1) - clock.GetUtcNow());
        directory.ExpirePresence();
        Assert.Empty(alerts.Take());

        clock.Advance(TimeSpan.FromSeconds(1));
        directory.ExpirePresence();
        Assert.Empty(After(SessionAlerts.Delay - TimeSpan.FromSeconds(1)));
        Assert.Equal(session.Id, Alert(After(TimeSpan.FromSeconds(1))).SessionId);
    }

    [Fact]
    public async Task ARemovedDeviceIsAwayAtOnceAlsoWhileItsConnectionIsLost()
    {
        await using var computer = Connect("computer", hosts: true);
        await using var phone = Connect("phone");
        var tablet = Connect("tablet");
        var session = Hosted(computer);
        directory.Present(phone, Presence.Kodosi);
        directory.Present(tablet, Presence.Kodosi);
        Report(computer, session, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        directory.Remove(tablet);
        await tablet.DisposeAsync();
        directory.RemoveDevice(owner, "phone");
        directory.RemoveDevice(owner, "tablet");
        Assert.Equal(session.Id, Alert(After(SessionAlerts.Delay)).SessionId);
    }

    [Fact]
    public async Task APushOlderThanADayIsForgottenOnlyWhenItsSessionNoLongerWaitsOnAConnectedHost()
    {
        await using var computer = Connect("computer", hosts: true);
        var laptop = Connect("laptop", hosts: true);
        var waiting = Hosted(computer); var sleeping = Hosted(laptop); var later = Hosted(computer);
        Report(computer, waiting, "blocked");
        Report(laptop, sleeping, "done");
        Assert.Equal(2, After(SessionAlerts.Delay).Count);
        directory.Remove(laptop);
        await laptop.DisposeAsync();
        Assert.Empty(After(SessionAlerts.Remembered));
        Report(computer, later, "blocked");
        Assert.Equal([later.Id, waiting.Id], Assert.Single(After(SessionAlerts.Delay)).Pushed.Select(x => x.SessionId));
    }

    [Fact]
    public async Task AHostThatConnectsAgainWithTheSameStatusIsNotPushedAgain()
    {
        var computer = Connect("computer", hosts: true);
        var session = Hosted(computer);
        Report(computer, session, "blocked");
        Assert.Equal(session.Id, Alert(After(SessionAlerts.Delay)).SessionId);
        directory.Remove(computer);
        await computer.DisposeAsync();
        Assert.Empty(After(SessionAlerts.Delay));

        await using var again = Connect("computer", hosts: true);
        Hosted(again, session);
        Report(again, session, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        Report(again, session, "done");
        Assert.Empty(Withdrawn(alerts.Take()));
        Assert.Equal("done", Alert(After(SessionAlerts.Delay)).Status.State);
    }

    [Fact]
    public async Task APushFromBeforeARestartOfTheServerIsNotSentAgainButANewStateIs()
    {
        var computer = Connect("computer", hosts: true);
        var waiting = Hosted(computer); var seen = Hosted(computer);
        Report(computer, waiting, "blocked");
        Report(computer, seen, "done");
        Assert.Equal(2, After(SessionAlerts.Delay).Count(notice => notice.Alert is not null));
        await computer.DisposeAsync();
        var saved = Restart();

        await using var again = Connect("computer", hosts: true);
        Hosted(again, waiting); Hosted(again, seen);
        Report(again, seen, "done", attention: false);
        alerts.Restore(saved);
        Assert.Equal([waiting.Id], Withdrawn(alerts.Take()));
        Assert.Equal([seen.Id], alerts.TakeUnsaved().Keys);
        Report(again, waiting, "blocked");
        Assert.Empty(After(SessionAlerts.Delay));
        Report(again, waiting, "done");
        Assert.Empty(Withdrawn(alerts.Take()));
        var alert = Alert(After(SessionAlerts.Delay));
        Assert.Equal((waiting.Id, "done"), (alert.SessionId, alert.Status.State));
    }

    [Fact]
    public async Task AWaitThatAHostReportedBeforeThePushesCameBackGetsNoSecondPush()
    {
        var computer = Connect("computer", hosts: true);
        var session = Hosted(computer);
        Report(computer, session, "blocked");
        Alert(After(SessionAlerts.Delay));
        await computer.DisposeAsync();
        var saved = Restart();

        await using var again = Connect("computer", hosts: true);
        Hosted(again, session);
        Report(again, session, "blocked");
        alerts.Restore(saved);
        Assert.Empty(After(ConnectionDirectory.PresenceLease));
        Assert.Empty(alerts.TakeUnsaved());
    }

    [Fact]
    public async Task ARestoredPushIsTakenBackWhenItsHostCameBackWithoutTheWaitAndKeptWhileItsHostIsAway()
    {
        var computer = Connect("computer", hosts: true); var laptop = Connect("laptop", hosts: true);
        var answered = Hosted(computer); var asleep = Hosted(laptop);
        Report(computer, answered, "blocked");
        Report(laptop, asleep, "blocked");
        Assert.Equal(2, After(SessionAlerts.Delay).Count);
        await computer.DisposeAsync();
        await laptop.DisposeAsync();
        var saved = Restart();

        await using var again = Connect("computer", hosts: true);
        Hosted(again, answered);
        alerts.Restore(saved);
        Assert.Empty(After(ConnectionDirectory.PresenceLease - TimeSpan.FromSeconds(1)));
        Assert.Equal([asleep.Id], Withdrawn(After(TimeSpan.FromSeconds(1))));
        Assert.Equal([answered.Id], alerts.TakeUnsaved().Keys);
    }

    [Fact]
    public async Task EachPushAndEachWithdrawalWaitsToBeSavedAndTheNewerOneWins()
    {
        await using var computer = Connect("computer", hosts: true);
        var session = Hosted(computer);
        Report(computer, session, "blocked");
        Alert(After(SessionAlerts.Delay));
        var pushed = alerts.TakeUnsaved();
        Assert.Equal(new PushRecord(owner, session.Id, new SessionStatus("claude", "blocked", null, 1, true), clock.GetUtcNow()), pushed[session.Id]);
        Assert.Empty(alerts.TakeUnsaved());
        Report(computer, session, "working", attention: false);
        alerts.SaveLater(pushed);
        Assert.Null(Assert.Single(alerts.TakeUnsaved()).Value);
    }

    [Fact]
    public async Task AWithdrawalThatANewerNoticeOfTheSamePersonFollowsInTheSameSecondIsNotSent()
    {
        await using var computer = Connect("computer", hosts: true);
        var answered = Hosted(computer); var next = Hosted(computer);
        Report(computer, answered, "blocked");
        Alert(After(SessionAlerts.Delay));
        clock.Advance(TimeSpan.FromSeconds(10));
        Report(computer, next, "blocked");
        clock.Advance(SessionAlerts.Delay - TimeSpan.FromSeconds(1));
        Report(computer, answered, "blocked", attention: false);
        var notice = Assert.Single(After(TimeSpan.FromSeconds(1)));
        Assert.Equal(next.Id, notice.Alert?.SessionId);
        Assert.Equal([next.Id], notice.Pushed.Select(x => x.SessionId));
    }

    [Fact]
    public async Task APushIsWithdrawnWhenItsSessionIsSeenChangesOrEndsButNotWhenItsHostDisconnects()
    {
        var computer = Connect("computer", hosts: true);
        var seen = Hosted(computer); var changed = Hosted(computer); var closed = Hosted(computer); var ended = Hosted(computer);
        foreach (var session in new[] { seen, changed, closed, ended })
        {
            Report(computer, session, "blocked");
            Assert.Equal(session.Id, Alert(After(SessionAlerts.Delay)).SessionId);
        }

        Report(computer, seen, "blocked", attention: false);
        Assert.Equal([ended.Id, closed.Id, changed.Id], Withdrawn(alerts.Take()));
        Report(computer, changed, "working", attention: false);
        Assert.Equal([ended.Id, closed.Id], Withdrawn(alerts.Take()));
        directory.Unhost(computer, closed.Id);
        Assert.Equal([ended.Id], Withdrawn(alerts.Take()));
        directory.Remove(computer);
        await computer.DisposeAsync();
        Assert.Empty(alerts.Take());
        directory.RemoveSession(ended.Id, owner);
        Assert.Empty(Withdrawn(alerts.Take()));
    }

    [Fact]
    public async Task OnlyAWaitHasASoundAndAPersonHearsAtMostOneEachThirtySeconds()
    {
        await using var computer = Connect("computer", hosts: true);
        var finished = Hosted(computer); var first = Hosted(computer); var second = Hosted(computer); var third = Hosted(computer);
        Report(computer, finished, "done");
        Assert.False(Alert(After(SessionAlerts.Delay)).Sound);
        Report(computer, first, "blocked");
        clock.Advance(SessionAlerts.Delay - TimeSpan.FromSeconds(1));
        Report(computer, second, "blocked");
        Assert.True(Alert(After(TimeSpan.FromSeconds(1))).Sound);
        Report(computer, third, "blocked");
        var quiet = SessionAlerts.SoundSpacing - TimeSpan.FromSeconds(1);
        Assert.False(Alert(After(quiet)).Sound);
        Assert.True(Alert(After(SessionAlerts.SoundSpacing - quiet)).Sound);
    }

    [Fact]
    public async Task APersonGetsAtMostAHundredAndTwentyPushesAnHourAndWithdrawalsDoNotCount()
    {
        await using var computer = Connect("computer", hosts: true);
        var sessions = Enumerable.Range(0, SessionAlerts.MostEachHour + 1).Select(_ => Hosted(computer)).ToArray();
        int Wait(IEnumerable<Session> some)
        {
            foreach (var session in some) Report(computer, session, "blocked");
            var pushed = After(SessionAlerts.Delay).Count(x => x.Alert is not null);
            foreach (var session in some) Report(computer, session, "working", attention: false);
            return pushed;
        }
        var half = SessionAlerts.MostEachHour / 2;
        Assert.Equal(half, Wait(sessions[..half]));
        Assert.Equal(half, Wait(sessions[half..^1]));
        Assert.Equal(0, Wait(sessions[^1..]));
        clock.Advance(SessionAlerts.Hour);
        Assert.Equal(1, Wait(sessions[^1..]));
    }
}
