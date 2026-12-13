using System.Net;
using System.Net.Http.Headers;
using System.Net.Http.Json;
using System.Net.WebSockets;
using System.Text.Json;
using Kodosi.Admission;
using Kodosi.Data;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Logging;
using Npgsql;
using Xunit;
using static Kodosi.HostTests.BackendApplication;

namespace Kodosi.HostTests;

public sealed class IntegrationTests(PostgresFixture postgres)
{
    [Fact]
    public async Task AReportReachesTheLogAsOneLineAndAnswersTheSameForEveryUserName()
    {
        var reports = new ReportLog();
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken),
            services => services.AddSingleton<ILoggerProvider>(reports));
        using var reporter = await app.EnrollAsync("reporter");
        var me = await CallAsync(reporter, HttpMethod.Get, "/api/me");
        foreach (var username in new[] { me.GetProperty("handle").GetString()!, "No-Such-Person" })
        {
            using var request = await SignedAsync(reporter, HttpMethod.Post, "/api/friends/reports", new { username, note = "first line\nsecond line" });
            using var response = await reporter.Client.SendAsync(request, TestContext.Current.CancellationToken);
            Assert.Equal(HttpStatusCode.NoContent, response.StatusCode);
            Assert.Empty(await response.Content.ReadAsByteArrayAsync(TestContext.Current.CancellationToken));
            Assert.True(reports.Lines.TryDequeue(out var line));
            Assert.Contains(username.ToLowerInvariant(), line, StringComparison.Ordinal);
            Assert.Contains("first line second line", line, StringComparison.Ordinal);
            Assert.DoesNotContain('\n', line);
        }
        Assert.Empty(reports.Lines);
    }

    private sealed class ReportLog : ILoggerProvider
    {
        public System.Collections.Concurrent.ConcurrentQueue<string> Lines { get; } = new();
        public ILogger CreateLogger(string categoryName) => new Writer(categoryName == "Kodosi.Reports" ? Lines : null);
        public void Dispose() { }

        private sealed class Writer(System.Collections.Concurrent.ConcurrentQueue<string>? lines) : ILogger
        {
            public IDisposable? BeginScope<TState>(TState state) where TState : notnull => null;
            public bool IsEnabled(LogLevel logLevel) => lines is not null;
            public void Log<TState>(LogLevel logLevel, EventId eventId, TState state, Exception? exception, Func<TState, Exception?, string> formatter) =>
                lines?.Enqueue(formatter(state, exception));
        }
    }

    [Fact]
    public async Task FriendsInAProjectHearTheStatusOfASessionAndWhenItsHostGoesOffline()
    {
        var ct = TestContext.Current.CancellationToken;
        var connection = await postgres.CreateDatabaseAsync(ct);
        var clock = new ManualClock();
        await using var app = BackendApplication.WithClock(connection, clock);
        using var owner = await app.EnrollAsync("owner");
        using var member = await app.EnrollAsync("member");
        using var outsider = await app.EnrollAsync("outsider");
        var project = Guid.CreateVersion7();
        await CallAsync(owner, HttpMethod.Post, "/api/projects", new { id = project, name = "Project" });
        await using (var db = PostgresFixture.Context(connection))
        {
            db.ProjectMembers.Add(new ProjectMember { ProjectId = project, UserId = member.Fixture.UserId });
            var (first, second) = Kodosi.Friends.FriendService.Pair(owner.Fixture.UserId, member.Fixture.UserId);
            db.Friendships.Add(new Friendship { FirstUserId = first, SecondUserId = second, RequestedBy = owner.Fixture.UserId, Accepted = true, CreatedAt = DateTimeOffset.UtcNow });
            await db.SaveChangesAsync(ct);
        }
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await CallAsync(owner, HttpMethod.Post, "/api/sessions", new { id, incarnationId = incarnation, name = "Agent", hostDeviceId = owner.Fixture.DeviceId, hostName = "Host", projectId = project });
        using var viewer = await app.ConnectAsync(member);
        using var stranger = await app.ConnectAsync(outsider);
        using var host = await app.ConnectAsync(owner);
        static async Task<JsonElement> SessionAsync(WebSocket socket)
        {
            while (true)
            {
                var message = await JsonAsync(socket);
                if (message.GetProperty("type").GetString() == "terminal") return message;
            }
        }
        await SendAsync(host, new { type = "host", sessionId = id, incarnationId = incarnation });
        var online = await SessionAsync(viewer);
        Assert.Equal(incarnation, online.GetProperty("incarnationId").GetGuid());
        Assert.True(online.GetProperty("online").GetBoolean());
        Assert.Equal(JsonValueKind.Null, online.GetProperty("status").ValueKind);

        var status = new { program = "claude", state = "blocked", kind = "permission", attention = true };
        clock.Advance(Kodosi.TerminalConnections.SessionPresence.Spacing);
        await SendAsync(host, new { type = "status", sessionId = id, incarnationId = incarnation, status });
        var heard = (await SessionAsync(viewer)).GetProperty("status");
        Assert.Equal("permission", heard.GetProperty("kind").GetString());
        Assert.False(heard.TryGetProperty("attention", out _));
        var listed = (await CallAsync(member, HttpMethod.Get, "/api/sessions")).EnumerateArray().Single().GetProperty("status");
        Assert.Equal("blocked", listed.GetProperty("state").GetString());
        Assert.False(listed.TryGetProperty("attention", out _));
        Assert.True((await CallAsync(owner, HttpMethod.Get, $"/api/sessions/{id}")).GetProperty("status").GetProperty("attention").GetBoolean());

        clock.Advance(Kodosi.TerminalConnections.SessionPresence.Spacing);
        await host.CloseOutputAsync(WebSocketCloseStatus.NormalClosure, null, ct);
        var offline = await SessionAsync(viewer);
        Assert.False(offline.GetProperty("online").GetBoolean());
        Assert.Equal(JsonValueKind.Null, offline.GetProperty("status").ValueKind);
        Assert.Equal(JsonValueKind.Null, (await CallAsync(member, HttpMethod.Get, "/api/sessions")).EnumerateArray().Single().GetProperty("status").ValueKind);

        await SendAsync(stranger, new { type = "ping" });
        for (var message = await JsonAsync(stranger); message.GetProperty("type").GetString() != "pong"; message = await JsonAsync(stranger))
            Assert.NotEqual("terminal", message.GetProperty("type").GetString());
    }

    [Fact]
    public async Task BaselineHasOnlyCurrentStateAndRefusesAnUnknownDatabase()
    {
        var connection = await postgres.CreateEmptyDatabaseAsync(TestContext.Current.CancellationToken);
        await using var db = PostgresFixture.Context(connection);
        await DatabaseSetup.MigrateAsync(db, TestContext.Current.CancellationToken);
        Assert.Equal(db.Database.GetMigrations(), await db.Database.GetAppliedMigrationsAsync(TestContext.Current.CancellationToken));
        await DatabaseSetup.MigrateAsync(db, TestContext.Current.CancellationToken);
        var oldConnection = await postgres.CreateEmptyDatabaseAsync(TestContext.Current.CancellationToken);
        await using var old = PostgresFixture.Context(oldConnection);
        await old.Database.ExecuteSqlRawAsync("CREATE TABLE legacy_marker (id integer); INSERT INTO legacy_marker VALUES (17)", TestContext.Current.CancellationToken);
        await Assert.ThrowsAsync<InvalidOperationException>(() => DatabaseSetup.MigrateAsync(old, TestContext.Current.CancellationToken));
        await using var inspect = new NpgsqlConnection(oldConnection); await inspect.OpenAsync(TestContext.Current.CancellationToken);
        await using var command = new NpgsqlCommand("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public'", inspect);
        Assert.Equal(1L, await command.ExecuteScalarAsync(TestContext.Current.CancellationToken));
        command.CommandText = "SELECT id FROM legacy_marker";
        Assert.Equal(17, await command.ExecuteScalarAsync(TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task HttpBoundaryRejectsMissingIdentityWrongAudienceAndReplay()
    {
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken));
        using var anonymous = app.CreateClient();
        using var denied = await anonymous.GetAsync("/api/me", TestContext.Current.CancellationToken); Assert.Equal(HttpStatusCode.Unauthorized, denied.StatusCode);
        var health = await anonymous.GetFromJsonAsync<JsonElement>("/health/live", TestContext.Current.CancellationToken);
        Assert.Equal(ContractVersions.Api, health.GetProperty("apiContractVersion").GetInt32());
        Assert.Equal(ContractVersions.OldestApi, health.GetProperty("oldestApiContractVersion").GetInt32());
        Assert.Equal(ContractVersions.OldestTerminalConnection, health.GetProperty("oldestTerminalConnectionProtocolVersion").GetInt32());
        foreach (var audience in new[] { "wrong-audience", "KODOSI-APP" })
        {
            anonymous.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", app.Token("bad", audience));
            using var rejected = await anonymous.GetAsync("/api/me", TestContext.Current.CancellationToken);
            Assert.Equal(HttpStatusCode.Unauthorized, rejected.StatusCode);
        }
        anonymous.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", app.Token("unenrolled"));
        using var unenrolled = await anonymous.GetAsync("/api/sessions", TestContext.Current.CancellationToken); Assert.Equal(HttpStatusCode.PreconditionRequired, unenrolled.StatusCode);
        using var owner = await app.EnrollAsync("owner");
        using var proof = await SignedAsync(owner, HttpMethod.Get, "/api/sessions");
        using var first = await owner.Client.SendAsync(proof, TestContext.Current.CancellationToken); await SuccessAsync(first);
        using var other = await app.EnrollAsync("other");
        foreach (var (device, session) in new[] { (owner.Fixture.DeviceId, "not-a-session"), (owner.Fixture.DeviceId, other.Session), (other.Fixture.DeviceId, owner.Session) })
        {
            using var wrong = new HttpRequestMessage(HttpMethod.Get, "/api/sessions");
            wrong.Headers.Add("X-Kodosi-Device-Id", device); wrong.Headers.Add("X-Kodosi-Device-Session", session);
            using var refused = await owner.Client.SendAsync(wrong, TestContext.Current.CancellationToken);
            Assert.Equal(HttpStatusCode.PreconditionRequired, refused.StatusCode);
        }
        var challenge = await owner.Client.PostAsync("/api/me/devices/challenge", null, TestContext.Current.CancellationToken);
        var challengeId = (await challenge.Content.ReadFromJsonAsync<JsonElement>(TestContext.Current.CancellationToken)).GetProperty("challengeId").GetGuid();
        using var forged = await owner.Client.PostAsJsonAsync("/api/me/device-sessions", new
        {
            deviceId = owner.Fixture.DeviceId, challengeId, signature = Convert.ToBase64String(other.Fixture.Sign(new byte[40])),
        }, TestContext.Current.CancellationToken);
        Assert.Equal(HttpStatusCode.Forbidden, forged.StatusCode);
    }

    [Fact]
    public async Task StalePreparedProofCannotMutateAfterDeviceRevocation()
    {
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken));
        using var owner = await app.EnrollAsync("owner");
        using var stale = await SignedAsync(owner, HttpMethod.Post, "/api/projects", new { id = Guid.CreateVersion7(), name = "Forbidden" });
        await using var scope = app.Services.CreateAsyncScope();
        var gate = scope.ServiceProvider.GetRequiredService<AccountGate>();
        var held = await gate.EnterAsync(owner.Fixture.UserId, TestContext.Current.CancellationToken);
        var pending = owner.Client.SendAsync(stale, TestContext.Current.CancellationToken);
        try
        {
            var db = scope.ServiceProvider.GetRequiredService<KodosiDbContext>();
            await db.Devices.Where(x => x.Id == owner.Fixture.DeviceId).ExecuteUpdateAsync(set => set.SetProperty(x => x.Revoked, true), TestContext.Current.CancellationToken);
            Assert.False(pending.IsCompleted);
        }
        finally { held.Dispose(); }
        using var response = await pending;
        Assert.Equal(HttpStatusCode.Forbidden, response.StatusCode);
        Assert.Empty(await scope.ServiceProvider.GetRequiredService<KodosiDbContext>().Projects.ToListAsync(TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task RealSocketJourneySharesOnlyChosenSessionAndRevocationEndsControl()
    {
        long refused = 0, relayed = 0;
        using var meter = new System.Diagnostics.Metrics.MeterListener
        {
            InstrumentPublished = (instrument, listener) => { if (instrument.Meter.Name == ServerMetrics.MeterName) listener.EnableMeasurementEvents(instrument); },
        };
        meter.SetMeasurementEventCallback<long>((instrument, value, _, _) =>
        {
            if (instrument.Name == "kodosi.connections.refused") Interlocked.Add(ref refused, value);
            if (instrument.Name == "kodosi.relay.bytes")
            {
                long seen;
                while ((seen = Interlocked.Read(ref relayed)) < value && Interlocked.CompareExchange(ref relayed, value, seen) != seen) { }
            }
        });
        meter.Start();
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken));
        using var owner = await app.EnrollAsync("owner"); using var friend = await app.EnrollAsync("friend");
        var asked = await CallAsync(owner, HttpMethod.Post, "/api/friends/requests", new { username = "friend", check = true });
        await CallAsync(owner, HttpMethod.Post, "/api/friends/requests", new { userId = asked.GetProperty("userId").GetGuid() });
        await CallAsync(friend, HttpMethod.Post, "/api/friends/requests/owner/accept");
        async Task<(HttpStatusCode Status, string? Tag)> IdentityAsync(ApiDevice actor, string identity, string? known = null)
        {
            using var request = await SignedAsync(actor, HttpMethod.Get, identity);
            if (known is not null) request.Headers.TryAddWithoutValidation("If-None-Match", known);
            using var response = await actor.Client.SendAsync(request, TestContext.Current.CancellationToken);
            return (response.StatusCode, response.Headers.ETag?.ToString());
        }
        var ownerIdentity = $"/api/users/{owner.Fixture.UserId}/identity";
        var (found, tag) = await IdentityAsync(friend, ownerIdentity);
        Assert.Equal(HttpStatusCode.OK, found); Assert.NotNull(tag);
        Assert.Equal(HttpStatusCode.NotModified, (await IdentityAsync(friend, ownerIdentity, tag)).Status);
        Assert.Equal(HttpStatusCode.OK, (await IdentityAsync(friend, ownerIdentity, "\"other\"")).Status);
        Assert.Equal((HttpStatusCode.NotModified, tag), await IdentityAsync(owner, "/api/me/identity", tag));
        var project = Guid.CreateVersion7();
        await CallAsync(owner, HttpMethod.Post, "/api/projects", new { id = project, name = "Project" });
        var invite = Guid.CreateVersion7();
        await CallAsync(owner, HttpMethod.Post, $"/api/projects/{project}/invitations", new { id = invite, userId = friend.Fixture.UserId });
        await CallAsync(friend, HttpMethod.Post, $"/api/projects/invitations/{invite}/accept");
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7(); var path = $"/api/sessions/{id}";
        await CallAsync(owner, HttpMethod.Post, "/api/sessions", new { id, incarnationId = incarnation, name = "Shell", hostDeviceId = owner.Fixture.DeviceId, hostName = "Host", projectId = (Guid?)null });
        Assert.Empty((await CallAsync(friend, HttpMethod.Get, "/api/sessions")).EnumerateArray());
        Assert.Equal(project, (await CallAsync(friend, HttpMethod.Get, $"/api/projects/{project}")).GetProperty("project").GetProperty("id").GetGuid());
        var otherSession = await Assert.ThrowsAnyAsync<Exception>(() => app.ConnectAsync(owner with { Session = friend.Session }));
        Assert.False(otherSession is OperationCanceledException, "The server gave no answer.");
        using var host = await app.ConnectAsync(owner);
        using var viewer = await app.ConnectAsync(friend);
        async Task<JsonElement> NextAsync(WebSocket socket, string type)
        {
            while (true)
            {
                var message = await JsonAsync(socket);
                if (message.GetProperty("type").GetString() == type) return message;
            }
        }
        var early = Guid.CreateVersion7();
        await SendAsync(viewer, new { type = "open", pipe = early, sessionId = id, incarnationId = incarnation });
        Assert.Equal(404, (await NextAsync(viewer, "closed")).GetProperty("status").GetInt32());
        await SendAsync(host, new { type = "host", sessionId = id, incarnationId = incarnation });
        await SendAsync(host, new { type = "ping" });
        await NextAsync(host, "pong");
        await SendAsync(viewer, new { type = "host", sessionId = id, incarnationId = incarnation });
        Assert.NotEqual(0, (await NextAsync(viewer, "unhosted")).GetProperty("status").GetInt32());
        var shared = await CallAsync(owner, HttpMethod.Put, path + "/members", new { incarnationId = incarnation, expectedRevision = 1, userIds = new[] { friend.Fixture.UserId } });
        var revision = shared.GetProperty("authorizationRevision").GetInt64();
        Assert.True((await CallAsync(friend, HttpMethod.Get, path)).GetProperty("hostOnline").GetBoolean());
        var pipe = Guid.CreateVersion7();
        await SendAsync(viewer, new { type = "open", pipe, sessionId = id, incarnationId = incarnation });
        var notice = await NextAsync(host, "viewer");
        Assert.Equal(pipe, notice.GetProperty("pipe").GetGuid());
        Assert.Equal(id, notice.GetProperty("sessionId").GetGuid());
        Assert.Equal(friend.Fixture.UserId, notice.GetProperty("userId").GetGuid());
        Assert.Equal(friend.Fixture.DeviceId, notice.GetProperty("deviceId").GetString());
        var toHost = new byte[70_000]; Random.Shared.NextBytes(toHost);
        await viewer.SendAsync(PipeFrame(pipe, toHost), WebSocketMessageType.Binary, true, TestContext.Current.CancellationToken);
        async Task<byte[]> BinaryAsync(WebSocket socket)
        {
            while (true)
            {
                var frame = await FrameAsync(socket);
                if (frame.Type == WebSocketMessageType.Binary) return frame.Bytes;
            }
        }
        Assert.Equal(PipeFrame(pipe, toHost), await BinaryAsync(host));
        // Mix fragmented full blocks with short and oversized tails. Reusing
        // either socket's buffer must not leak bytes or reorder messages.
        const int block = MessageReader.RelayBlockBytes;
        var ct = TestContext.Current.CancellationToken;
        foreach (int size in new[] { block, block, block - 1, 19, block + 1, block })
        {
            var frame = PipeFrame(pipe, toHost[..(size - ConnectionEndpoints.PipeIdBytes)]);
            await viewer.SendAsync(frame.AsMemory(0, 8), WebSocketMessageType.Binary, false, ct);
            await viewer.SendAsync(frame.AsMemory(8), WebSocketMessageType.Binary, true, ct);
            Assert.Equal(frame, await BinaryAsync(host));
        }
        var toViewer = new byte[] { 1, 2, 3 };
        await host.SendAsync(PipeFrame(pipe, toViewer), WebSocketMessageType.Binary, true, TestContext.Current.CancellationToken);
        Assert.Equal(PipeFrame(pipe, toViewer), await BinaryAsync(viewer));
        await host.SendAsync(PipeFrame(Guid.CreateVersion7(), toViewer), WebSocketMessageType.Binary, true, TestContext.Current.CancellationToken);
        await CallAsync(owner, HttpMethod.Put, path + "/members", new { incarnationId = incarnation, expectedRevision = revision, userIds = Array.Empty<Guid>() });
        Assert.Empty((await CallAsync(friend, HttpMethod.Get, "/api/sessions")).EnumerateArray());
        Assert.Equal(403, (await NextAsync(viewer, "closed")).GetProperty("status").GetInt32());
        Assert.Equal(pipe, (await NextAsync(host, "closed")).GetProperty("pipe").GetGuid());
        Assert.Equal(id, (await NextAsync(host, "accessChanged")).GetProperty("sessionId").GetGuid());
        await viewer.SendAsync(PipeFrame(pipe, toHost), WebSocketMessageType.Binary, true, TestContext.Current.CancellationToken);
        await SendAsync(viewer, new { type = "open", pipe = Guid.CreateVersion7(), sessionId = id, incarnationId = incarnation });
        Assert.Equal(404, (await NextAsync(viewer, "closed")).GetProperty("status").GetInt32());
        await SendAsync(host, new { type = "ping" });
        Assert.Equal("pong", (await NextAsync(host, "pong")).GetProperty("type").GetString());
        for (var wait = 0; wait < 100 && Interlocked.Read(ref refused) < 3; wait++) await Task.Delay(20, TestContext.Current.CancellationToken);
        meter.RecordObservableInstruments();
        Assert.True(Interlocked.Read(ref relayed) >= toHost.Length + toViewer.Length);
        Assert.True(Interlocked.Read(ref refused) >= 3);
    }
}
