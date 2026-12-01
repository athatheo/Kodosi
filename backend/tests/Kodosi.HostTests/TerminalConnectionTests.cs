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
    public async Task APersonHoldsOnlyTheirShareOfTheRelayQueuesAndAFrameCountsTheMemoryThatItTakes()
    {
        var budget = new RelayBudget(4 * 1024 * 1024, 1024 * 1024);
        var person = Guid.CreateVersion7();
        var phone = Connection(new FakeSocket(blockWrites: true), person, "phone", budget);
        await using var laptop = Connection(new FakeSocket(blockWrites: true), person, "laptop", budget);
        await using var other = Connection(new FakeSocket(blockWrites: true), Guid.CreateVersion7(), "other", budget);
        var allocated = GC.GetAllocatedBytesForCurrentThread();
        while (phone.Relay(new byte[17]) == Relayed.Sent) { }
        allocated = GC.GetAllocatedBytesForCurrentThread() - allocated;
        Assert.InRange(budget.Used, allocated, 1024 * 1024);
        Assert.Equal(Relayed.Slow, laptop.Relay(new byte[17]));
        Assert.Equal(Relayed.Sent, other.Relay(new byte[17]));
        await phone.DisposeAsync();
        Assert.Equal(Relayed.Sent, laptop.Relay(new byte[17]));
    }

    [Fact]
    public async Task APipeEndsWithABusyMessageWhenAllRelayQueuesAreFull()
    {
        var directory = new ConnectionDirectory(TimeProvider.System, 1024 * 1024); var state = NewSession();
        var (host, hostSocket) = Device(directory, device: "host"); await using var disposeHost = host;
        await using var slow = Connection(new FakeSocket(blockWrites: true), Guid.CreateVersion7(), "slow", directory.Relays);
        directory.Register(host); directory.Register(slow); directory.Host(host, state);
        var pipe = Guid.CreateVersion7();
        directory.Open(slow, pipe, state);
        var frame = BackendApplication.PipeFrame(pipe, new byte[64 * 1024]);
        while (directory.Relay(host, pipe, frame) > 0) { }
        var closed = await hostSocket.NextAsync("closed");
        Assert.Equal(pipe, closed.GetProperty("pipe").GetGuid());
        Assert.Equal("The Kodosi server is busy. Open the session again in a moment.", closed.GetProperty("message").GetString());
        Assert.True(slow.IsOpen); Assert.True(host.IsOpen);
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
    public async Task EachDeviceOfAPersonHearsWhetherAnotherOfTheirDevicesIsInKodosiOrHereAlsoOverAShortLossOfItsConnection()
    {
        var clock = new ManualClock(); var directory = new ConnectionDirectory(clock); var user = Guid.CreateVersion7();
        var (computer, computerSocket) = Device(directory, user, "computer", hosts: true);
        var (laptop, laptopSocket) = Device(directory, user, "laptop", hosts: true);
        var (phone, phoneSocket) = Device(directory, user, "phone");
        await using var disposeComputer = computer; await using var disposeLaptop = laptop; await using var disposePhone = phone;
        foreach (var device in new[] { computer, laptop, phone }) { directory.Register(device); directory.Ready(device); }
        foreach (var socket in new[] { computerSocket, laptopSocket, phoneSocket }) Assert.Equal((false, false), Others(await socket.NextAsync("presence")));

        directory.Present(computer, Presence.Kodosi);
        Assert.Equal((true, false), Others(await laptopSocket.NextAsync("presence")));
        Assert.Equal((true, false), Others(await phoneSocket.NextAsync("presence")));
        directory.Present(laptop, Presence.Here);
        Assert.Equal((false, true), Others(await computerSocket.NextAsync("presence")));
        Assert.Equal((true, true), Others(await phoneSocket.NextAsync("presence")));
        directory.Remove(computer);
        var (again, againSocket) = Device(directory, user, "computer", hosts: true);
        await using var disposeAgain = again;
        directory.Register(again); directory.Ready(again);
        Assert.Equal((false, true), Others(await againSocket.NextAsync("presence")));
        directory.Present(laptop, Presence.Away);
        Assert.Equal((true, false), Others(await phoneSocket.NextAsync("presence")));
        directory.Remove(again);
        clock.Advance(ConnectionDirectory.PresenceGrace);
        directory.ExpirePresence();
        Assert.Equal((false, false), Others(await phoneSocket.NextAsync("presence")));
        Assert.Equal((false, false), Others(await laptopSocket.NextAsync("presence")));
    }

    private static (bool Kodosi, bool Here) Others(JsonElement notice) => (notice.GetProperty("kodosi").GetBoolean(), notice.GetProperty("here").GetBoolean());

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
    public async Task TheWatchdogEndsAConnectionWhoseRelayQueueStaysNearlyFull()
    {
        var ct = TestContext.Current.CancellationToken;
        var clock = new ManualClock(); var directory = new ConnectionDirectory(TimeProvider.System); var reader = new GatedSocket();
        await using var slow = new DeviceConnection(reader, Guid.CreateVersion7(), "slow", directory.Relays, clock);
        directory.Register(slow);
        var watchdog = new ConnectionWatchdog(directory, clock, Microsoft.Extensions.Logging.Abstractions.NullLogger<ConnectionWatchdog>.Instance);
        var frame = new byte[256 * 1024];
        void Fill()
        {
            while (slow.Relay(frame) == Relayed.Sent) { }
        }
        async Task<bool> PassAsync(int frames)
        {
            await reader.PassAsync(frames);
            clock.Advance(TimeSpan.FromSeconds(20)); slow.Heard();
            await watchdog.RunAsync(ct);
            return slow.IsOpen;
        }

        Fill();
        Assert.True(await PassAsync(1));
        Assert.True(await PassAsync(20));
        Fill();
        Assert.True(await PassAsync(1));
        Assert.False(await PassAsync(1));
    }

    [Fact]
    public async Task AStoppingServerClosesEachConnectionAsARestartKeepsNoRouteAndTakesNoConnectionAfterThat()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var state = NewSession(); var socket = new ClosingSocket();
        await using var host = Connection(socket, Guid.CreateVersion7(), "host", directory.Relays);
        directory.Register(host); directory.Host(host, state);
        directory.StopAll();
        Assert.False(host.IsOpen);
        Assert.False(host.Send([1]));
        var (status, description) = await socket.Closed.Task.WaitAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);
        Assert.Equal((WebSocketCloseStatus)1012, status);
        Assert.Equal("The Kodosi server is restarting.", description);
        var (again, _) = Device(directory, host.UserId, "host", hosts: true); await using var disposeAgain = again;
        Assert.Equal(503, Assert.Throws<ApiException>(() => directory.Register(again)).Status);
        Assert.Equal((0, 0, 0), directory.Counts());
        Assert.False(IsOnline(directory, state.Id));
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
    public async Task AComputerTakesFewCallsAtOnceAndItsLossEndsThemAndTellsTheOtherDevices()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var user = Guid.CreateVersion7();
        var (computer, _) = Device(directory, user, "computer", hosts: true);
        var (laptop, laptopSocket) = Device(directory, user, "laptop", hosts: true);
        await using var disposeComputer = computer; await using var disposeLaptop = laptop;
        foreach (var device in new[] { computer, laptop }) { directory.Register(device); directory.Ready(device); }
        Assert.Equal(["computer", "laptop"], Hosts(await laptopSocket.NextAsync("hosts")));
        var calls = Enumerable.Range(0, ConnectionDirectory.MaximumCalls).Select(_ => Guid.CreateVersion7()).ToArray();
        foreach (var call in calls) directory.Call(laptop, call, "computer");
        Assert.Equal(503, Assert.Throws<ApiException>(() => directory.Call(laptop, Guid.CreateVersion7(), "computer")).Status);
        directory.Close(laptop, calls[0]);
        directory.Call(laptop, Guid.CreateVersion7(), "computer");

        directory.Remove(computer);
        Assert.Equal(["laptop"], Hosts(await laptopSocket.NextAsync("hosts")));
        var closed = await laptopSocket.NextAsync("closed");
        Assert.Equal(409, closed.GetProperty("status").GetInt32());
        Assert.Equal("That computer is not online.", closed.GetProperty("message").GetString());
        Assert.Equal((1, 0, 0), directory.Counts());
    }

    [Fact]
    public async Task AComputerThatConnectsAgainBeforeItsOldConnectionEndsStaysReachable()
    {
        var directory = new ConnectionDirectory(TimeProvider.System); var user = Guid.CreateVersion7();
        var (old, _) = Device(directory, user, "computer", hosts: true);
        var (computer, computerSocket) = Device(directory, user, "computer", hosts: true);
        var (laptop, laptopSocket) = Device(directory, user, "laptop");
        await using var disposeOld = old; await using var disposeComputer = computer; await using var disposeLaptop = laptop;
        directory.Register(old); directory.Ready(old);
        directory.Register(computer); directory.Ready(computer);
        Assert.Equal(["computer"], Hosts(await computerSocket.NextAsync("hosts")));
        directory.Register(laptop); directory.Ready(laptop);
        Assert.Equal(["computer"], Hosts(await laptopSocket.NextAsync("hosts")));
        var pipe = Guid.CreateVersion7();
        directory.Call(laptop, pipe, "computer");
        Assert.Equal(pipe, (await computerSocket.NextAsync("caller")).GetProperty("pipe").GetGuid());
    }

    private static string[] Hosts(JsonElement notice) => notice.GetProperty("deviceIds").EnumerateArray().Select(x => x.GetString()!).ToArray();

    private static bool IsOnline(ConnectionDirectory directory, Guid sessionId) => directory.Live(sessionId).Online;

    private sealed class StuckSocket : FakeSocket
    {
        public TaskCompletionSource Sending { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public override Task SendAsync(ArraySegment<byte> buffer, WebSocketMessageType type, bool endOfMessage, CancellationToken ct)
        { Sending.TrySetResult(); return Task.Delay(Timeout.Infinite, ct); }
    }

    private sealed class GatedSocket : FakeSocket
    {
        private readonly SemaphoreSlim started = new(0), gate = new(0);
        private bool sending;

        public override async Task SendAsync(ArraySegment<byte> buffer, WebSocketMessageType type, bool endOfMessage, CancellationToken ct)
        {
            started.Release();
            await gate.WaitAsync(ct);
        }

        public async Task PassAsync(int frames)
        {
            var ct = TestContext.Current.CancellationToken;
            if (!sending) Assert.True(await started.WaitAsync(TimeSpan.FromSeconds(5), ct));
            sending = true;
            for (var passed = 0; passed < frames; passed++)
            {
                gate.Release();
                Assert.True(await started.WaitAsync(TimeSpan.FromSeconds(5), ct));
            }
        }
    }

    private sealed class ClosingSocket : FakeSocket
    {
        public TaskCompletionSource<(WebSocketCloseStatus Status, string? Description)> Closed { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public override Task CloseOutputAsync(WebSocketCloseStatus closeStatus, string? statusDescription, CancellationToken cancellationToken)
        { Closed.TrySetResult((closeStatus, statusDescription)); return base.CloseOutputAsync(closeStatus, statusDescription, cancellationToken); }
    }
}
