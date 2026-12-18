using System.Buffers.Binary;
using System.Net.WebSockets;
using System.Text;
using System.Text.Json;
using Kodosi.Data;
using Kodosi.TerminalConnections;
using Xunit;

namespace Kodosi.HostTests;

public sealed class TerminalConnectionTests
{
    private static Session NewSession() => new() { Id = Guid.CreateVersion7(), IncarnationId = Guid.CreateVersion7(), AuthorizationRevision = 1 };
    private static DeviceConnection Connection(WebSocket socket, Guid user, string device, RelayBudget relays) =>
        new(socket, user, device, relays, TimeProvider.System);

    private static (DeviceConnection Connection, CapturingSocket Socket) Device(ConnectionDirectory directory, Guid? user = null, string device = "viewer",
        bool hosts = false)
    {
        var socket = new CapturingSocket();
        return (new DeviceConnection(socket, user ?? Guid.CreateVersion7(), device, directory.Relays, TimeProvider.System, hosts), socket);
    }

    [Fact]
    public async Task AnAlreadyQueuedExpiryCannotCloseARenewedConnection()
    {
        var clock = new ManualClock();
        var directory = new ConnectionDirectory(clock);
        await using var connection = new DeviceConnection(new FakeSocket(), Guid.CreateVersion7(), "viewer", directory.Relays, clock);
        var first = clock.GetUtcNow() + TimeSpan.FromSeconds(5);
        connection.ExtendUntil(first);
        using var renewal = clock.CreateTimer(_ => connection.ExtendUntil(first + TimeSpan.FromSeconds(5)), null,
            TimeSpan.FromSeconds(4), Timeout.InfiniteTimeSpan);
        clock.Advance(TimeSpan.FromSeconds(5));
        Assert.False(connection.Expired.IsCancellationRequested);
        clock.Advance(TimeSpan.FromSeconds(5));
        Assert.True(connection.Expired.IsCancellationRequested);
    }

    [Fact]
    public async Task ALongConnectionExpiresAtItsRenewedDeadline()
    {
        var clock = new ManualClock();
        var directory = new ConnectionDirectory(clock);
        await using var connection = new DeviceConnection(new FakeSocket(), Guid.CreateVersion7(), "viewer", directory.Relays, clock);
        var first = clock.GetUtcNow() + TimeSpan.FromDays(60);
        connection.ExtendUntil(first);
        clock.Advance(TimeSpan.FromDays(50));
        Assert.False(connection.Expired.IsCancellationRequested);
        connection.ExtendUntil(first + TimeSpan.FromDays(1));
        clock.Advance(TimeSpan.FromDays(10));
        Assert.False(connection.Expired.IsCancellationRequested);
        clock.Advance(TimeSpan.FromDays(1));
        Assert.True(connection.Expired.IsCancellationRequested);
    }

    [Fact]
    public async Task TheHostIsToldWhoConnectsAndOnlyTheTwoEndsOfAPipeCanUseIt()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var state = NewSession();
        var (host, hostSocket) = Device(directory, device: "host"); var (viewer, viewerSocket) = Device(directory); var (other, otherSocket) = Device(directory, device: "other");
        await using var disposeHost = host; await using var disposeViewer = viewer; await using var disposeOther = other;
        directory.Register(host); directory.Register(viewer); directory.Register(other);
        directory.Host(host, state);
        Assert.True(IsOnline(directory, state.Id));
        var pipe = Guid.CreateVersion7();
        directory.Open(viewer, pipe, state);
        var notice = await hostSocket.NextAsync("viewer");
        Assert.Equal(pipe, notice.GetProperty("pipe").GetGuid());
        Assert.Equal(state.Id, notice.GetProperty("sessionId").GetGuid());
        Assert.Equal(viewer.UserId, notice.GetProperty("userId").GetGuid());
        Assert.Equal("viewer", notice.GetProperty("deviceId").GetString());
        Assert.Equal(409, Assert.Throws<ApiException>(() => directory.Open(other, pipe, state)).Status);

        var up = BackendApplication.PipeFrame(pipe, [1, 2]); var down = BackendApplication.PipeFrame(pipe, [3]);
        Assert.Equal(up.Length, directory.Relay(viewer, pipe, up));
        Assert.Equal(up, await hostSocket.BinaryAsync());
        Assert.Equal(down.Length, directory.Relay(host, pipe, down));
        Assert.Equal(down, await viewerSocket.BinaryAsync());
        Assert.Equal(0, directory.Relay(other, pipe, up));
        Assert.Equal(0, directory.Relay(viewer, Guid.CreateVersion7(), up));
        directory.Close(other, pipe);
        Assert.Equal(up.Length, directory.Relay(viewer, pipe, up));

        directory.Close(viewer, pipe);
        Assert.Equal(pipe, (await hostSocket.NextAsync("closed")).GetProperty("pipe").GetGuid());
        Assert.Equal(0, directory.Relay(host, pipe, down));
        Assert.True(otherSocket.Quiet);
    }

    [Fact]
    public async Task EachEndOfAPipeGetsItsOwnSlotOfOneRelayThatOutlastsTheLastPipeOfTheDevicesOnlyBriefly()
    {
        var clock = new ManualClock(); var directory = new ConnectionDirectory(clock); var state = NewSession();
        var (host, hostSocket) = Device(directory, device: "host"); var (viewer, viewerSocket) = Device(directory); var (other, _) = Device(directory, device: "other");
        await using var disposeHost = host; await using var disposeViewer = viewer; await using var disposeOther = other;
        directory.Register(host); directory.Register(viewer); directory.Register(other);
        directory.Host(host, state);
        var (first, second) = (Guid.CreateVersion7(), Guid.CreateVersion7());
        directory.Open(viewer, first, state);
        directory.RelayBetween(other, first);
        Assert.Equal(0, directory.Allocations.Count);
        directory.RelayBetween(viewer, first);
        var (toViewer, toHost) = (await viewerSocket.NextAsync("relayed"), await hostSocket.NextAsync("relayed"));
        Assert.Equal(toViewer.GetProperty("allocation").GetString(), toHost.GetProperty("allocation").GetString());
        var allocation = directory.Allocations.Find(BinaryPrimitives.ReadUInt64BigEndian([0, .. toViewer.GetProperty("allocation").GetBytesFromBase64()]))!;
        Assert.NotNull(allocation);
        foreach (var told in new[] { toViewer, toHost })
            Assert.Equal(allocation.Secrets[told.GetProperty("slot").GetInt32()], told.GetProperty("secret").GetBytesFromBase64());
        Assert.NotEqual(toViewer.GetProperty("slot").GetInt32(), toHost.GetProperty("slot").GetInt32());

        directory.Open(viewer, second, state);
        directory.Close(viewer, first);
        clock.Advance(ConnectionDirectory.RelayGrace);
        directory.SweepRelays();
        Assert.Same(allocation, directory.Allocations.Find(allocation.Id));
        directory.Close(host, second);
        directory.SweepRelays();
        Assert.Same(allocation, directory.Allocations.Find(allocation.Id));
        clock.Advance(ConnectionDirectory.RelayGrace);
        directory.SweepRelays();
        Assert.Null(directory.Allocations.Find(allocation.Id));
    }

    [Fact]
    public async Task AnOfflineOrFullSessionRefusesViewers()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var state = NewSession();
        var (viewer, _) = Device(directory); await using var disposeViewer = viewer; directory.Register(viewer);
        Assert.Equal(409, Assert.Throws<ApiException>(() => directory.Open(viewer, Guid.CreateVersion7(), state)).Status);
        var (host, _) = Device(directory, device: "host"); await using var disposeHost = host; directory.Register(host);
        directory.Host(host, state);
        var replaced = new Session { Id = state.Id, IncarnationId = Guid.CreateVersion7() };
        Assert.Equal(409, Assert.Throws<ApiException>(() => directory.Open(viewer, Guid.CreateVersion7(), replaced)).Status);
        for (var index = 0; index < 64; index++) directory.Open(viewer, Guid.CreateVersion7(), state);
        Assert.Equal(503, Assert.Throws<ApiException>(() => directory.Open(viewer, Guid.CreateVersion7(), state)).Status);
        directory.Unhost(viewer, state.Id);
        Assert.True(IsOnline(directory, state.Id));
        directory.Unhost(host, state.Id);
        Assert.False(IsOnline(directory, state.Id));
        Assert.Equal((2, 0, 0), directory.Counts());
    }

    [Fact]
    public async Task RevocationClosesOnlyThePipesOfRemovedPeopleAndTellsTheHost()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var state = NewSession();
        var (host, hostSocket) = Device(directory, device: "host"); var (kept, keptSocket) = Device(directory); var (removed, removedSocket) = Device(directory);
        await using var disposeHost = host; await using var disposeKept = kept; await using var disposeRemoved = removed;
        directory.Register(host); directory.Register(kept); directory.Register(removed); directory.Host(host, state);
        var keptPipe = Guid.CreateVersion7(); var removedPipe = Guid.CreateVersion7();
        directory.Open(kept, keptPipe, state); directory.Open(removed, removedPipe, state);

        directory.Revoke(state.Id, (user, _) => user != removed.UserId);
        Assert.Equal(403, (await removedSocket.NextAsync("closed")).GetProperty("status").GetInt32());
        Assert.Equal(removedPipe, (await hostSocket.NextAsync("closed")).GetProperty("pipe").GetGuid());
        Assert.Equal(state.Id, (await hostSocket.NextAsync("accessChanged")).GetProperty("sessionId").GetGuid());
        Assert.True(kept.IsOpen); Assert.True(removed.IsOpen); Assert.True(host.IsOpen);
        var frame = BackendApplication.PipeFrame(keptPipe, [7]);
        Assert.Equal(frame.Length, directory.Relay(host, keptPipe, frame));
        Assert.Equal(frame, await keptSocket.BinaryAsync());
        Assert.Equal(0, directory.Relay(removed, removedPipe, BackendApplication.PipeFrame(removedPipe, [7])));
    }

    [Fact]
    public async Task ARemovedOrReplacedDeviceConnectionLosesItsPipesAndItsHostedSessions()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var hosted = NewSession(); var watched = NewSession();
        var user = Guid.CreateVersion7();
        var (lost, _) = Device(directory, user, "lost"); var (otherHost, otherSocket) = Device(directory, device: "other"); var (guest, guestSocket) = Device(directory); var (keptViewer, _) = Device(directory, user, "kept");
        await using var disposeLost = lost; await using var disposeOther = otherHost; await using var disposeGuest = guest; await using var disposeKept = keptViewer;
        directory.Register(lost); directory.Register(otherHost); directory.Register(guest); directory.Register(keptViewer);
        directory.Host(lost, hosted); directory.Host(otherHost, watched);
        var guestPipe = Guid.CreateVersion7(); var lostPipe = Guid.CreateVersion7(); var keptPipe = Guid.CreateVersion7();
        directory.Open(guest, guestPipe, hosted); directory.Open(lost, lostPipe, watched); directory.Open(keptViewer, keptPipe, watched);

        directory.RemoveDevice(user, "lost");
        Assert.False(lost.IsOpen); Assert.True(otherHost.IsOpen); Assert.True(keptViewer.IsOpen); Assert.True(guest.IsOpen);
        Assert.False(IsOnline(directory, hosted.Id)); Assert.True(IsOnline(directory, watched.Id));
        Assert.Equal(409, (await guestSocket.NextAsync("closed")).GetProperty("status").GetInt32());
        Assert.Equal(lostPipe, (await otherSocket.NextAsync("closed")).GetProperty("pipe").GetGuid());
        Assert.Equal((3, 1, 1), directory.Counts());

        var (again, _) = Device(directory, otherHost.UserId, "other"); await using var disposeAgain = again;
        directory.Register(again);
        Assert.False(otherHost.IsOpen); Assert.True(again.IsOpen);
        Assert.False(IsOnline(directory, watched.Id));
        Assert.Equal((3, 0, 0), directory.Counts());
        directory.Remove(otherHost);
        Assert.True(again.IsOpen);
        directory.Host(again, watched);
        Assert.True(IsOnline(directory, watched.Id));
    }

    [Fact]
    public async Task APipeThatIsTooSlowIsClosedAndTheDeviceConnectionStaysOpen()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var state = NewSession();
        var (host, hostSocket) = Device(directory, device: "host"); await using var disposeHost = host;
        await using var slow = Connection(new FakeSocket(blockWrites: true), Guid.CreateVersion7(), "slow", directory.Relays);
        directory.Register(host); directory.Register(slow); directory.Host(host, state);
        var pipe = Guid.CreateVersion7();
        directory.Open(slow, pipe, state);
        var frame = BackendApplication.PipeFrame(pipe, new byte[256 * 1024]);
        var relayed = 0;
        while (directory.Relay(host, pipe, frame) > 0) relayed++;
        Assert.InRange(relayed, 32, 80);
        Assert.Equal(pipe, (await hostSocket.NextAsync("closed")).GetProperty("pipe").GetGuid());
        Assert.True(slow.IsOpen); Assert.True(host.IsOpen);
    }

    [Fact]
    public async Task OnlyAViewsTrialAndReceiptCanBeDroppedWhenTheRelayIsFull()
    {
        var directory = new ConnectionDirectory(TimeProvider.System, 1024); var session = NewSession();
        var (host, hostSocket) = Device(directory, device: "host", hosts: true);
        var (viewer, viewerSocket) = Device(directory, host.UserId);
        await using var disposeHost = host; await using var disposeViewer = viewer;
        directory.Register(host); directory.Ready(host); directory.Register(viewer); directory.Host(host, session);
        var view = Guid.CreateVersion7();
        directory.Open(viewer, view, session);
        byte[] copy = [3, 0, 0, 0, 0, 0, 0, 0, 1, 42];
        byte[] receipt = [4, 0, 0, 0, 0, 0, 0, 0, 1];
        await using (var busy = Connection(new FakeSocket(blockWrites: true), Guid.CreateVersion7(), "busy", directory.Relays))
        {
            Assert.Equal(Relayed.Sent, busy.Relay(new byte[1024 - DeviceConnection.FrameOverhead]));
            Assert.Equal(0, directory.Relay(viewer, view, BackendApplication.PipeFrame(view, copy)));
            Assert.Equal(0, directory.Relay(host, view, BackendApplication.PipeFrame(view, receipt)));
            Assert.Equal(1, directory.Counts().Pipes);

            var call = Guid.CreateVersion7();
            directory.Call(viewer, call, "host");
            Assert.Equal(0, directory.Relay(viewer, call, BackendApplication.PipeFrame(call, copy)));
            Assert.Equal(503, (await viewerSocket.NextAsync("closed")).GetProperty("status").GetInt32());
            Assert.Equal(call, (await hostSocket.NextAsync("closed")).GetProperty("pipe").GetGuid());
        }
        var frame = BackendApplication.PipeFrame(view, copy);
        Assert.Equal(frame.Length, directory.Relay(viewer, view, frame));
        Assert.Equal(frame, await hostSocket.BinaryAsync());
        directory.Revoke(session.Id, (_, _) => false);
        Assert.Equal(403, (await viewerSocket.NextAsync("closed")).GetProperty("status").GetInt32());
        Assert.Equal(0, directory.Relay(viewer, view, frame));
    }

    [Fact]
    public async Task AllRelayQueuesShareOneServerLimitThatAClosedConnectionFrees()
    {
        var budget = new RelayBudget(1024 * 1024);
        var first = Connection(new FakeSocket(blockWrites: true), Guid.CreateVersion7(), "first", budget);
        await using var second = Connection(new FakeSocket(blockWrites: true), Guid.CreateVersion7(), "second", budget);
        var frame = new byte[64 * 1024 - DeviceConnection.FrameOverhead];
        var sent = 0;
        while (first.Relay(frame) == Relayed.Sent) sent++;
        Assert.Equal(16, sent);
        Assert.Equal(Relayed.Busy, second.Relay(frame));
        await first.DisposeAsync();
        Assert.Equal(0, budget.Used);
        Assert.Equal(Relayed.Sent, second.Relay(frame));
    }

    [Fact]
    public async Task PooledRelayBlocksStayChargedThroughTheWriteAndReleaseOnAbort()
    {
        const int cost = MessageReader.RelayBlockBytes + DeviceConnection.FrameOverhead;
        var budget = new RelayBudget(2 * cost);
        var socket = new StuckSocket();
        var frame = new byte[MessageReader.RelayBlockBytes];
        await using (var connection = Connection(socket, Guid.CreateVersion7(), "viewer", budget))
        {
            frame[0] = 1;
            Assert.Equal(Relayed.Sent, connection.Relay(frame));
            var sending = await socket.Sending.Task.WaitAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);
            frame[0] = 2;
            Assert.Equal(Relayed.Sent, connection.Relay(frame));
            Assert.Equal(Relayed.Busy, connection.Relay(frame));
            Assert.Equal(1, sending[0]);
            Assert.Equal(2 * cost, budget.Used);
        }
        Assert.Equal(0, budget.Used);
    }

    [Fact]
    public async Task APersonHoldsOnlyTheirShareOfTheRelayQueuesAndAFrameCountsTheMemoryThatItTakes()
    {
        var budget = new RelayBudget(4 * 1024 * 1024, 1024 * 1024);
        var person = Guid.CreateVersion7();
        var phone = Connection(new FakeSocket(blockWrites: true), person, "phone", budget);
        await using var laptop = Connection(new FakeSocket(blockWrites: true), person, "laptop", budget);
        await using var other = Connection(new FakeSocket(blockWrites: true), Guid.CreateVersion7(), "other", budget);
        var frame = new byte[17];
        var allocated = GC.GetAllocatedBytesForCurrentThread();
        while (phone.Relay(frame) == Relayed.Sent) { }
        allocated = GC.GetAllocatedBytesForCurrentThread() - allocated;
        Assert.InRange(budget.Used, allocated, 1024 * 1024);
        Assert.Equal(Relayed.Slow, laptop.Relay(new byte[17]));
        Assert.Equal(Relayed.Sent, other.Relay(new byte[17]));
        await phone.DisposeAsync();
        Assert.Equal(Relayed.Sent, laptop.Relay(new byte[17]));
    }

    [Fact]
    public async Task OnlyTheHostingConnectionSetsTheStatusAndTheStatusEndsWithIt()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var state = NewSession();
        var changed = new List<Guid>(); directory.HostChanged += changed.Add;
        var (host, _) = Device(directory, device: "host"); var (other, _) = Device(directory, device: "other");
        await using var disposeHost = host; await using var disposeOther = other;
        directory.Register(host); directory.Register(other); directory.Host(host, state);
        var status = new SessionStatus("claude", "blocked", "permission");
        directory.Share(other, state.Id, state.IncarnationId, status);
        directory.Share(host, state.Id, Guid.CreateVersion7(), status);
        Assert.Null(directory.Live(state.Id).Status);
        directory.Share(host, state.Id, state.IncarnationId, status);
        directory.Share(host, state.Id, state.IncarnationId, new SessionStatus("claude", "blocked", "permission"));
        Assert.Equal(status, directory.Live(state.Id).Status);
        directory.Remove(host);
        Assert.Null(directory.Live(state.Id).Status);
        Assert.False(IsOnline(directory, state.Id));
        Assert.Equal(Enumerable.Repeat(state.Id, 3), changed);
    }

    [Fact]
    public void ASessionStatusCarriesOnlyTheAgentAndTheState()
    {
        static SessionStatus? Read(string status) => SessionStatus.Checked(((StatusMessage)Wire.Decode(Encoding.UTF8.GetBytes(
            $$"""{"incarnationId":"{{Guid.Empty}}","sessionId":"{{Guid.Empty}}","status":{{status}},"type":"status"}"""))).Status);
        Assert.Equal(new SessionStatus("claude", "blocked", "question"), Read("""{"kind":"question","program":"claude","state":"blocked"}"""));
        Assert.Equal(new SessionStatus("claude", "working", Account: 2), Read("""{"account":2,"program":"claude","state":"working"}"""));
        Assert.Equal(new SessionStatus("claude", "done", Attention: true), Read("""{"attention":true,"program":"claude","state":"done"}"""));
        Assert.Null(Read("null"));
        foreach (var invalid in new[] { """{"state":"blocked","message":"Allow the command?"}""", """{"program":"Claude Code"}""" })
            Assert.ThrowsAny<Exception>(() => Read(invalid));
    }

    [Fact]
    public async Task OnlyTheDevicesOfItsOwnerHearThatASessionNeedsAttention()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var state = NewSession(); var owner = Guid.CreateVersion7();
        var (computer, _) = Device(directory, owner, "computer", hosts: true); var (phone, phoneSocket) = Device(directory, owner, "phone");
        var (friend, friendSocket) = Device(directory, device: "friend");
        await using var disposeComputer = computer; await using var disposePhone = phone; await using var disposeFriend = friend;
        directory.Register(computer); directory.Register(phone); directory.Register(friend); directory.Host(computer, state);
        directory.Share(computer, state.Id, state.IncarnationId, new SessionStatus("claude", "done", Attention: true));

        directory.NotifySession(state.Id, state.IncarnationId, owner, "computer", [owner, friend.UserId]);
        Assert.True((await phoneSocket.NextAsync("terminal")).GetProperty("status").GetProperty("attention").GetBoolean());
        var shown = (await friendSocket.NextAsync("terminal")).GetProperty("status");
        Assert.Equal("done", shown.GetProperty("state").GetString());
        Assert.False(shown.TryGetProperty("attention", out _));
    }

    [Fact]
    public async Task TheWatchdogEndsASilentConnectionAndOneThatDoesNotTakeItsMessages()
    {
        var ct = TestContext.Current.CancellationToken;
        var clock = new ManualClock(); var directory = new ConnectionDirectory(TimeProvider.System); var stuck = new StuckSocket();
        await using var quiet = new DeviceConnection(new FakeSocket(), Guid.CreateVersion7(), "quiet", directory.Relays, clock);
        await using var talking = new DeviceConnection(new FakeSocket(), Guid.CreateVersion7(), "talking", directory.Relays, clock);
        await using var slow = new DeviceConnection(stuck, Guid.CreateVersion7(), "slow", directory.Relays, clock);
        directory.Register(quiet); directory.Register(talking); directory.Register(slow);
        var watchdog = new ConnectionWatchdog(directory, clock, Microsoft.Extensions.Logging.Abstractions.NullLogger<ConnectionWatchdog>.Instance);
        Assert.True(slow.Send([1]));
        await stuck.Sending.Task.WaitAsync(TimeSpan.FromSeconds(5), ct);

        clock.Advance(ConnectionWatchdog.SendLimit + TimeSpan.FromSeconds(1)); talking.Heard(); slow.Heard();
        await watchdog.RunAsync(ct);
        Assert.True(quiet.IsOpen); Assert.True(talking.IsOpen); Assert.False(slow.IsOpen);

        clock.Advance(ConnectionWatchdog.Silence - ConnectionWatchdog.SendLimit); talking.Heard();
        await watchdog.RunAsync(ct);
        Assert.False(quiet.IsOpen); Assert.True(talking.IsOpen);
    }

    [Fact]
    public async Task ADeviceCallsOnlyAnotherConnectedComputerOfItsPerson()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var user = Guid.CreateVersion7();
        var (computer, computerSocket) = Device(directory, user, "computer", hosts: true);
        var (phone, phoneSocket) = Device(directory, user, "phone");
        var (stranger, _) = Device(directory, device: "stranger", hosts: true);
        await using var disposeComputer = computer; await using var disposePhone = phone; await using var disposeStranger = stranger;
        directory.Register(computer); directory.Register(phone); directory.Register(stranger);
        directory.Ready(computer); directory.Ready(stranger);
        Assert.True(phoneSocket.Quiet);
        directory.Ready(phone);
        Assert.Equal(["computer"], Hosts(await phoneSocket.NextAsync("hosts")));

        var pipe = Guid.CreateVersion7();
        directory.Call(phone, pipe, "computer");
        var caller = await computerSocket.NextAsync("caller");
        Assert.Equal(pipe, caller.GetProperty("pipe").GetGuid());
        Assert.Equal(user, caller.GetProperty("userId").GetGuid());
        Assert.Equal("phone", caller.GetProperty("deviceId").GetString());
        var up = BackendApplication.PipeFrame(pipe, [1]); var down = BackendApplication.PipeFrame(pipe, [2]);
        Assert.Equal(up.Length, directory.Relay(phone, pipe, up));
        Assert.Equal(up, await computerSocket.BinaryAsync());
        Assert.Equal(down.Length, directory.Relay(computer, pipe, down));
        Assert.Equal(down, await phoneSocket.BinaryAsync());

        foreach (var (from, to) in new[] { (phone, "stranger"), (phone, "phone"), (computer, "computer"), (computer, "phone"), (phone, "missing") })
            Assert.Equal(409, Assert.Throws<ApiException>(() => directory.Call(from, Guid.CreateVersion7(), to)).Status);
    }

    [Fact]
    public async Task RevocationsBetweenCheckAndRegistrationMoveTheMatchingCounter()
    {
        var directory = new ConnectionDirectory(TimeProvider.System);
        var state = NewSession();
        var (host, _) = Device(directory, device: "host");
        var (viewer, _) = Device(directory, device: "viewer");
        await using var disposeHost = host;
        await using var disposeViewer = viewer;

        var beforeHost = directory.DeviceRevocation(host.UserId);
        directory.RemoveSession(state.Id, host.UserId);
        Assert.Equal(beforeHost, directory.Register(host));

        var beforeViewer = directory.DeviceRevocation(viewer.UserId);
        directory.RemoveDevice(viewer.UserId, viewer.DeviceId);
        Assert.NotEqual(beforeViewer, directory.Register(viewer));

        directory.Host(host, state);
        var beforeOpen = directory.SessionRevocation(viewer.UserId, state.Id);
        Assert.Equal(beforeOpen, directory.Open(viewer, Guid.CreateVersion7(), state));

        var beforeRevokedOpen = directory.SessionRevocation(viewer.UserId, state.Id);
        directory.Revoke(state.Id, (_, _) => true);
        Assert.NotEqual(beforeRevokedOpen, directory.Open(viewer, Guid.CreateVersion7(), state));

        var unhosted = NewSession();
        var beforeUnhostedRevoke = directory.SessionRevocation(viewer.UserId, unhosted.Id);
        directory.Revoke(unhosted.Id, (_, _) => false);
        Assert.NotEqual(beforeUnhostedRevoke, directory.SessionRevocation(viewer.UserId, unhosted.Id));
    }

    private static string[] Hosts(JsonElement notice) => notice.GetProperty("deviceIds").EnumerateArray().Select(x => x.GetString()!).ToArray();

    private static bool IsOnline(ConnectionDirectory directory, Guid sessionId) => directory.Live(sessionId).Online;

    private sealed class StuckSocket : FakeSocket
    {
        public TaskCompletionSource<ArraySegment<byte>> Sending { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public override Task SendAsync(ArraySegment<byte> buffer, WebSocketMessageType type, bool endOfMessage, CancellationToken ct)
        { Sending.TrySetResult(buffer); return Task.Delay(Timeout.Infinite, ct); }
    }
}
