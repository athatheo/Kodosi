using System.Security.Cryptography;
using System.Text.Json;
using Kodosi.Data;
using Kodosi.Projects;
using Kodosi.Plans;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Diagnostics;
using Xunit;

namespace Kodosi.HostTests;

[Collection("PostgreSQL")]
public sealed class ProjectContentTests(PostgresFixture postgres)
{
    [Fact]
    public async Task SignedContentKeepsOneOrderedHistoryAndRejectsStaleTaskUpdates()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice");
        var project = Guid.CreateVersion7(); var task = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id, new(project, "Workspace"), ct);
        var state = JsonSerializer.SerializeToUtf8Bytes(new {
            roomId=project,ownerUserId=alice.User.Id,authorId=alice.User.Id,deviceId=alice.Device.Id,
            version=1,epoch=1,createdAtMs=DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),previousHash="",
            members=new Dictionary<Guid,object> { [alice.User.Id] = new {} },
            recipients=new[] { new { userId=alice.User.Id,deviceId=alice.Device.Id,kemCiphertext="AA==",@sealed=new { nonce="AA==",ciphertext="AA==" } } },
            previousKey=(object?)null
        }, TestJson.Options);
        await store.Projects.StoreKeysAsync(project, alice.User.Id, new(alice.Device.Id,Convert.ToBase64String(state),
            Convert.ToBase64String(alice.Fixture.Sign(Proofs.Tagged("kodosi-room-state-v1"u8,state)))),ct);
        ProjectService.ContentWrite Content(long expected, string kind="task") {
            var bytes = JsonSerializer.SerializeToUtf8Bytes(new { roomId=project,id=task,kind,version=expected+1,
                keyVersion=1,epoch=1,authorId=alice.User.Id,deviceId=alice.Device.Id,
                nonce=Convert.ToBase64String(new byte[12]),ciphertext=Convert.ToBase64String(new byte[20]) },TestJson.Options);
            return new(expected,alice.Device.Id,Convert.ToBase64String(bytes),
                Convert.ToBase64String(alice.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8,bytes))));
        }
        var first = Content(0);
        await store.Projects.PutContentAsync(project,task,alice.User.Id,first,ct);
        await store.Projects.PutContentAsync(project,task,alice.User.Id,first,ct);
        Assert.Equal(1,(await store.Db.ProjectItems.SingleAsync(ct)).Sequence);
        await store.Projects.PutContentAsync(project,task,alice.User.Id,Content(1),ct);
        var stale = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project,task,alice.User.Id,first,ct));
        Assert.Equal(409,stale.Status);
        var wrongType = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project,task,alice.User.Id,Content(2,"message"),ct));
        Assert.Equal(409,wrongType.Status);
        var page = JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(project,alice.User.Id,"task",0,null,1,ct),TestJson.Options);
        Assert.Equal(2,page.GetProperty("sequence").GetInt64());
        Assert.Single(page.GetProperty("items").EnumerateArray());
        Assert.False(page.GetProperty("hasMore").GetBoolean());
        var badSignature = first with { Signature=Convert.ToBase64String(new byte[IdentityWireFormat.MlDsa65SignatureLength]) };
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project,task,alice.User.Id,badSignature,ct));
    }

    [Fact]
    public async Task OnlyItsAuthorWritesTheNextVersionOfAMessageWhichKeepsItsPlaceInTheHistory()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        Guid first = Guid.CreateVersion7(), second = Guid.CreateVersion7(), third = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, first, alice.User.Id, Item(project, first, "message", 0, alice), ct);
        await store.Projects.PutContentAsync(project, second, bob.User.Id, Item(project, second, "message", 0, bob), ct);
        await store.Projects.PutContentAsync(project, third, alice.User.Id, Item(project, third, "message", 0, alice), ct);
        var other = await Assert.ThrowsAsync<ApiException>(() =>
            store.Projects.PutContentAsync(project, first, bob.User.Id, Item(project, first, "message", 1, bob), ct));
        Assert.Equal(403, other.Status);
        await store.Projects.PutContentAsync(project, first, alice.User.Id, Item(project, first, "message", 1, alice), ct);

        var changed = Assert.Single((await PageAsync(store, project, bob, 3, null, ct)).GetProperty("items").EnumerateArray());
        Assert.Equal((first, 2L, 4L, 1L), (changed.GetProperty("id").GetGuid(), changed.GetProperty("version").GetInt64(),
            changed.GetProperty("sequence").GetInt64(), changed.GetProperty("position").GetInt64()));
        Assert.Equal([first, second, third], Ids(await PageAsync(store, project, bob, 0, long.MaxValue, ct)));
        Assert.Equal([first], Ids(await PageAsync(store, project, bob, 0, 2, ct)));
    }

    [Fact]
    public async Task AClearHidesTheMessagesUpToItsPositionOnlyFromThePersonWhoClears()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        Guid first = Guid.CreateVersion7(), second = Guid.CreateVersion7(), third = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, first, alice.User.Id, Item(project, first, "message", 0, alice), ct);
        await store.Projects.PutContentAsync(project, second, bob.User.Id, Item(project, second, "message", 0, bob), ct);
        var beyond = await Assert.ThrowsAsync<ApiException>(() => store.Projects.ClearConversationAsync(project, alice.User.Id, 3, ct));
        Assert.Equal(400, beyond.Status);
        await store.Projects.ClearConversationAsync(project, alice.User.Id, 2, ct);
        await store.Projects.PutContentAsync(project, third, bob.User.Id, Item(project, third, "message", 0, bob), ct);
        await store.Projects.ClearConversationAsync(project, alice.User.Id, 1, ct);

        foreach (var (after, before) in new (long, long?)[] { (0, long.MaxValue), (0, null) })
        {
            var cleared = await PageAsync(store, project, alice, after, before, ct);
            Assert.Equal(2, cleared.GetProperty("clearedPosition").GetInt64());
            Assert.Equal([third], Ids(cleared));
            var kept = await PageAsync(store, project, bob, after, before, ct);
            Assert.Equal(0, kept.GetProperty("clearedPosition").GetInt64());
            Assert.Equal([first, second, third], Ids(kept));
        }
        var newest = JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(project, alice.User.Id, "message", 0, long.MaxValue, 1, ct),
            TestJson.Options);
        Assert.False(newest.GetProperty("hasMore").GetBoolean());
    }

    [Fact]
    public async Task AnUnreadMarkOfAProjectChatShowsOnlyInTheListOfThePersonWhoMarkedIt()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        async Task<bool> MarkedAsync(TestUser person) =>
            JsonSerializer.SerializeToElement(await store.Projects.ListAsync(person.User.Id, ct), TestJson.Options)
                .GetProperty("projects").EnumerateArray().Single().GetProperty("markedUnread").GetBoolean();

        await store.Projects.MarkUnreadAsync(project, bob.User.Id, true, ct);
        await store.Projects.MarkUnreadAsync(project, bob.User.Id, true, ct);
        Assert.True(await MarkedAsync(bob));
        Assert.False(await MarkedAsync(alice));
        await store.Projects.MarkUnreadAsync(project, bob.User.Id, false, ct);
        Assert.False(await MarkedAsync(bob));
    }

    [Fact]
    public async Task ASignedBodyThatNamesAFieldTwiceIsRefusedAsDevicesRefuseIt()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, _) = await TwoPersonProjectAsync(store, ct);
        var message = Guid.CreateVersion7();
        var body = System.Text.Encoding.UTF8.GetBytes(System.Text.Encoding.UTF8.GetString(Convert.FromBase64String(Item(project, message, "message", 0, alice).Body))
            .Replace("\"kind\":\"message\"", "\"kind\":\"task\",\"kind\":\"message\"", StringComparison.Ordinal));
        var twice = new ProjectService.ContentWrite(0, alice.Device.Id, Convert.ToBase64String(body),
            Convert.ToBase64String(alice.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, body))));
        await Assert.ThrowsAsync<JsonException>(() => store.Projects.PutContentAsync(project, message, alice.User.Id, twice, ct));
        Assert.False(await store.Db.ProjectItems.AnyAsync(ct));
    }

    private static async Task<(Guid Project, TestUser Alice, TestUser Bob)> TwoPersonProjectAsync(TestStore store, CancellationToken ct)
    {
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob");
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id, new(project, "Workspace"), ct);
        store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = project, UserId = bob.User.Id });
        await store.Db.SaveChangesAsync(ct);
        await store.Projects.StoreKeysAsync(project, alice.User.Id,
            Signed(alice, KeyState(project, alice, alice, 1, 1, "", [alice.User.Id, bob.User.Id], [alice, bob])), ct);
        return (project, alice, bob);
    }

    private static ProjectService.ContentWrite Item(Guid project, Guid id, string kind, long expected, TestUser author)
    {
        var bytes = JsonSerializer.SerializeToUtf8Bytes(new { roomId = project, id, kind, version = expected + 1,
            keyVersion = 1, epoch = 1, authorId = author.User.Id, deviceId = author.Device.Id,
            nonce = Convert.ToBase64String(new byte[12]), ciphertext = Convert.ToBase64String(new byte[20]) }, TestJson.Options);
        return new(expected, author.Device.Id, Convert.ToBase64String(bytes),
            Convert.ToBase64String(author.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, bytes))));
    }

    private static async Task<JsonElement> PageAsync(TestStore store, Guid project, TestUser reader, long after, long? before, CancellationToken ct) =>
        JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(project, reader.User.Id, before is null ? null : "message", after, before, 100, ct),
            TestJson.Options);

    private static Guid[] Ids(JsonElement page) => [.. page.GetProperty("items").EnumerateArray().Select(x => x.GetProperty("id").GetGuid())];

    [Fact]
    public async Task TheKeyHistoryComesInPagesOfABoundedSize()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice");
        var project = new Project { Id = Guid.CreateVersion7(), OwnerUserId = alice.User.Id, Name = "Workspace", KeyVersion = 10 };
        store.Db.Projects.Add(project);
        for (var version = 1; version <= 10; version++)
            store.Db.ProjectKeyStates.Add(new ProjectKeyState { ProjectId = project.Id, Version = version, Epoch = 1, Body = new byte[700_000],
                Signature = new byte[IdentityWireFormat.MlDsa65SignatureLength] });
        await store.Db.SaveChangesAsync(ct);
        async Task<long[]> PageAsync(long after)
        {
            var page = JsonSerializer.SerializeToElement(await store.Projects.KeyHistoryAsync(project.Id, alice.User.Id, after, ct), TestJson.Options);
            Assert.Equal(10, page.GetProperty("version").GetInt64());
            return page.GetProperty("states").EnumerateArray().Select(x => x.GetProperty("version").GetInt64()).ToArray();
        }
        Assert.Equal(new long[] { 1, 2, 3, 4, 5 }, await PageAsync(0));
        Assert.Equal(new long[] { 6, 7, 8, 9, 10 }, await PageAsync(5));
        Assert.Empty(await PageAsync(10));
        var stranger = await store.UserAsync("stranger");
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.KeyHistoryAsync(project.Id, stranger.User.Id, 0, ct));
    }

    [Fact]
    public async Task MembersHearWhichProjectChangedAndItsNewContentSequence()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice");
        var project = Guid.CreateVersion7(); var message = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id, new(project, "Workspace"), ct);
        var socket = new EventSocket();
        await using var link = new Kodosi.TerminalConnections.DeviceConnection(socket, alice.User.Id, alice.Device.Id, store.Connections.Relays, TimeProvider.System);
        store.Connections.Register(link);
        var state = JsonSerializer.SerializeToUtf8Bytes(new {
            roomId=project,ownerUserId=alice.User.Id,authorId=alice.User.Id,deviceId=alice.Device.Id,
            version=1,epoch=1,createdAtMs=DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),previousHash="",
            members=new Dictionary<Guid,object> { [alice.User.Id] = new {} },
            recipients=new[] { new { userId=alice.User.Id,deviceId=alice.Device.Id,kemCiphertext="AA==",@sealed=new { nonce="AA==",ciphertext="AA==" } } },
            previousKey=(object?)null
        }, TestJson.Options);
        await store.Projects.StoreKeysAsync(project, alice.User.Id, new(alice.Device.Id,Convert.ToBase64String(state),
            Convert.ToBase64String(alice.Fixture.Sign(Proofs.Tagged("kodosi-room-state-v1"u8,state)))),ct);
        var keys = await socket.NextAsync();
        Assert.Equal("projectContent", keys.GetProperty("surface").GetString());
        Assert.Equal(project, keys.GetProperty("projectId").GetGuid());
        Assert.False(keys.TryGetProperty("sequence", out _));
        var content = JsonSerializer.SerializeToUtf8Bytes(new { roomId=project,id=message,kind="message",version=1,
            keyVersion=1,epoch=1,authorId=alice.User.Id,deviceId=alice.Device.Id,
            nonce=Convert.ToBase64String(new byte[12]),ciphertext=Convert.ToBase64String(new byte[20]) },TestJson.Options);
        await store.Projects.PutContentAsync(project, message, alice.User.Id, new(0, alice.Device.Id, Convert.ToBase64String(content),
            Convert.ToBase64String(alice.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8,content)))), ct);
        var posted = await socket.NextAsync();
        Assert.Equal("projectContent", posted.GetProperty("surface").GetString());
        Assert.Equal(project, posted.GetProperty("projectId").GetGuid());
        Assert.Equal(1, posted.GetProperty("sequence").GetInt64());
    }

    [Fact]
    public async Task AConcurrentTerminalShareCannotRejoinAProjectAfterMemberRemoval()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob");
        var project = Guid.CreateVersion7(); var terminal = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id,new(project,"Workspace"),ct);
        var history = await store.KeyProjectAsync(project);
        store.Db.ProjectMembers.Add(new ProjectMember { ProjectId=project,UserId=bob.User.Id });
        await store.Db.SaveChangesAsync(ct);
        await store.Sessions.CreateAsync(bob.User.Id,bob.Approved,new(terminal,incarnation,"Bob's terminal",bob.Device.Id,"Bob",null),ct);
        var pause = new PauseSave();
        await using var removal = store.Fork(pause); await using var attachment = store.Fork();
        var removing = removal.Projects.RemoveMemberAsync(project,alice.User.Id,bob.User.Id,ct);
        await pause.Reached.Task.WaitAsync(TimeSpan.FromSeconds(5),ct);
        var attaching = attachment.Sessions.AttachAsync(terminal, bob.User.Id, bob.Approved,
            new(incarnation, project, bob.ProjectChoice(terminal, incarnation, project, 1, history)), ct);
        try {
            await store.AssertWaitsForALockAsync(attaching);
        } finally { pause.Resume.TrySetResult(); }
        await removing;
        await Assert.ThrowsAsync<ApiException>(async () => await attaching);
        store.Db.ChangeTracker.Clear();
        Assert.Null((await store.Db.Sessions.SingleAsync(ct)).ProjectId);
        Assert.Single(await store.Sessions.ListAsync(bob.User.Id, bob.Device.Id, ct));
    }

    private sealed class PauseSave : SaveChangesInterceptor
    {
        public TaskCompletionSource Reached { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource Resume { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public override async ValueTask<InterceptionResult<int>> SavingChangesAsync(DbContextEventData data, InterceptionResult<int> result, CancellationToken ct=default)
        { Reached.TrySetResult(); await Resume.Task.WaitAsync(ct); return result; }
    }

    [Fact]
    public async Task ProjectRecipientKeysOfAnAbsentMemberStayAvailableWhileTheIdentityIsRefused()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob"); var carol = await store.UserAsync("carol");
        var (first, second) = Kodosi.Friends.FriendService.Pair(alice.User.Id, bob.User.Id);
        store.Db.Friendships.Add(new Friendship { FirstUserId = first, SecondUserId = second, RequestedBy = alice.User.Id, Accepted = true, CreatedAt = DateTimeOffset.UtcNow });
        await store.Db.SaveChangesAsync(ct);
        var key = new byte[ProjectService.ProjectPublicKeyLength];
        await store.Projects.RegisterProjectKeyAsync(bob.User.Id, bob.Approved,
            new(Convert.ToBase64String(key), Convert.ToBase64String(bob.Fixture.Sign(Proofs.ProjectRecipient(bob.User.Id, bob.Device.Id, key)))), ct);
        var list = await store.Db.DeviceLists.SingleAsync(x => x.UserId == bob.User.Id, ct);
        list.ExpiresAtMs = DateTimeOffset.UtcNow.AddMinutes(-1).ToUnixTimeMilliseconds();
        await store.Db.SaveChangesAsync(ct);
        var refused = await Assert.ThrowsAsync<ApiException>(() => store.Devices.IdentityAsync(alice.User.Id, bob.User.Id, null, ct));
        Assert.Equal(400, refused.Status);
        var keys = JsonSerializer.SerializeToElement(await store.Projects.RecipientKeysAsync(alice.User.Id, bob.User.Id, ct), TestJson.Options);
        Assert.Equal(bob.Device.Id, Assert.Single(keys.EnumerateArray()).GetProperty("deviceId").GetString());
        var stranger = await Assert.ThrowsAsync<ApiException>(() => store.Projects.RecipientKeysAsync(carol.User.Id, bob.User.Id, ct));
        Assert.Equal(404, stranger.Status);
    }

    [Fact]
    public async Task ADeviceKeepsTheProjectKeyItRegisteredFirst()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var bob = await store.UserAsync("bob");
        ProjectService.RecipientKeyWrite Key(byte fill)
        {
            var key = Enumerable.Repeat(fill, ProjectService.ProjectPublicKeyLength).ToArray();
            return new(Convert.ToBase64String(key), Convert.ToBase64String(bob.Fixture.Sign(Proofs.ProjectRecipient(bob.User.Id, bob.Device.Id, key))));
        }
        await store.Projects.RegisterProjectKeyAsync(bob.User.Id, bob.Approved, Key(1), ct);
        await store.Projects.RegisterProjectKeyAsync(bob.User.Id, bob.Approved, Key(1), ct);
        var changed = await Assert.ThrowsAsync<ApiException>(() => store.Projects.RegisterProjectKeyAsync(bob.User.Id, bob.Approved, Key(2), ct));
        Assert.Equal(409, changed.Status);
        Assert.Equal(1, (await store.Db.ProjectRecipientKeys.SingleAsync(x => x.DeviceId == bob.Device.Id, ct)).PublicKey[0]);
    }

    [Fact]
    public async Task TheNextKeysOfAProjectKeepAMemberWhoseAccountWasDeletedButNoOtherPerson()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var bob = await store.UserAsync("bob"); var carol = await store.UserAsync("carol");
        var dave = await store.UserAsync("dave");
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Workspace"), ct);
        store.Db.ProjectMembers.AddRange(new ProjectMember { ProjectId = project, UserId = bob.User.Id }, new ProjectMember { ProjectId = project, UserId = carol.User.Id });
        await store.Db.SaveChangesAsync(ct);
        Guid[] members = [owner.User.Id, bob.User.Id, carol.User.Id];
        async Task<string> StoreAsync(TestUser author, long version, long epoch, string previous, Guid[] named, TestUser[] recipients)
        {
            var state = KeyState(project, owner, author, version, epoch, previous, named, recipients);
            await store.Projects.StoreKeysAsync(project, author.User.Id, Signed(author, state), ct);
            return Convert.ToHexStringLower(SHA256.HashData(state));
        }
        var history = await StoreAsync(owner, 1, 1, "", members, [owner, bob, carol]);
        await store.Accounts.DeleteSignedInAsync(carol.User, DateTimeOffset.UtcNow, ct);

        history = await StoreAsync(owner, 2, 2, history, members, [owner, bob]);
        foreach (var other in new[] { dave.User.Id, Guid.CreateVersion7() })
        {
            var refused = await Assert.ThrowsAsync<ApiException>(() => StoreAsync(owner, 3, 2, history, [.. members, other], [owner, bob]));
            Assert.Equal(409, refused.Status);
        }
        await StoreAsync(bob, 3, 2, history, members, [owner, bob]);
    }

    [Fact]
    public async Task AProjectKeyStateNamesNoMorePeopleThanAProjectCanHave()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var bob = await store.UserAsync("bob");
        await store.Friends.MutateAsync(owner.User.Id, "bob", "send", ct);
        await store.Friends.MutateAsync(bob.User.Id, "owner", "accept", ct);
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Workspace"), ct);
        Guid[] members = [owner.User.Id, .. Enumerable.Range(1, PlanLimits.Safety.ProjectPeople - 1).Select(_ => Guid.CreateVersion7())];
        var first = KeyState(project, owner, owner, 1, 1, "", members, [owner]);
        store.Db.ProjectKeyStates.Add(new ProjectKeyState { ProjectId = project, Version = 1, Epoch = 1, Body = first, Signature = new byte[IdentityWireFormat.MlDsa65SignatureLength] });
        (await store.Db.Projects.SingleAsync(x => x.Id == project, ct)).KeyVersion = 1;
        await store.Db.SaveChangesAsync(ct);

        var next = KeyState(project, owner, owner, 2, 1, Convert.ToHexStringLower(SHA256.HashData(first)), [.. members, bob.User.Id], [owner, bob]);
        var refused = await Assert.ThrowsAsync<ApiException>(() =>
            store.Projects.InviteAsync(project, owner.User.Id, new(Guid.CreateVersion7(), bob.User.Id, Signed(owner, next)), ct));
        Assert.Equal(("projectPeople", PlanLimits.Safety.ProjectPeople), (refused.Limit, refused.Most));
        store.Db.ChangeTracker.Clear();
        Assert.Empty(await store.Db.ProjectInvitations.ToListAsync(ct));
    }

    [Fact]
    public async Task TheServerStoresOnlyAKeyStateThatContinuesTheHistoryAndThatItsAuthorMayWrite()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var bob = await store.UserAsync("bob"); var carol = await store.UserAsync("carol");
        var dave = await store.UserAsync("dave");
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Workspace"), ct);
        store.Db.ProjectMembers.AddRange(new ProjectMember { ProjectId = project, UserId = bob.User.Id }, new ProjectMember { ProjectId = project, UserId = carol.User.Id });
        await store.Db.SaveChangesAsync(ct);
        Guid[] all = [owner.User.Id, bob.User.Id, carol.User.Id];
        TestUser[] devices = [owner, bob, carol];
        static string Hash(byte[] state) => Convert.ToHexStringLower(SHA256.HashData(state));
        async Task RefusedAsync(int status, string rule, TestUser caller, ProjectService.ProjectKeyWrite write)
        {
            var before = await store.Db.ProjectKeyStates.CountAsync(ct);
            var refused = await Assert.ThrowsAsync<ApiException>(() => store.Projects.StoreKeysAsync(project, caller.User.Id, write, ct));
            Assert.True(status == refused.Status, $"{rule}: {refused.Status} {refused.Message}");
            store.Db.ChangeTracker.Clear();
            Assert.Equal(before, await store.Db.ProjectKeyStates.CountAsync(ct));
        }

        await RefusedAsync(400, "a member writes the first keys", bob, Signed(bob, KeyState(project, owner, bob, 1, 1, "", all, devices)));
        await RefusedAsync(400, "the first keys start at a later epoch", owner, Signed(owner, KeyState(project, owner, owner, 1, 2, "", all, devices)));
        await RefusedAsync(400, "the first keys name a history", owner, Signed(owner, KeyState(project, owner, owner, 1, 1, Hash([1]), all, devices)));
        var first = KeyState(project, owner, owner, 1, 1, "", all, devices);
        await store.Projects.StoreKeysAsync(project, owner.User.Id, Signed(owner, first), ct);

        var next = KeyState(project, owner, owner, 2, 1, Hash(first), all, devices);
        await RefusedAsync(403, "another key signed the state", owner,
            new(owner.Device.Id, Convert.ToBase64String(next), Signed(bob, next).Signature));
        var asTheOwner = KeyState(project, owner, owner, 2, 1, Hash(first), all, devices, device: bob.Device.Id);
        await RefusedAsync(409, "a member sends a state that names the owner as its author", bob,
            new(bob.Device.Id, Convert.ToBase64String(asTheOwner), Signed(bob, asTheOwner).Signature));
        await RefusedAsync(409, "the state names another device than the one that signed", owner,
            Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), all, devices, device: "another device")));
        await RefusedAsync(400, "the state has no recipient", owner, Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), all, [])));
        await RefusedAsync(409, "the state is of another project", owner,
            Signed(owner, KeyState(Guid.CreateVersion7(), owner, owner, 2, 1, Hash(first), all, devices)));
        await RefusedAsync(409, "the state names another owner", owner, Signed(owner, KeyState(project, bob, owner, 2, 1, Hash(first), all, devices)));
        await RefusedAsync(409, "the state skips a version", owner, Signed(owner, KeyState(project, owner, owner, 3, 1, Hash(first), all, devices)));
        await RefusedAsync(409, "the state continues another history", owner, Signed(owner, KeyState(project, owner, owner, 2, 1, Hash([1]), all, devices)));
        await RefusedAsync(409, "the epoch jumps", owner, Signed(owner, KeyState(project, owner, owner, 2, 3, Hash(first), all, devices)));
        await RefusedAsync(400, "a recipient is no member", owner, Signed(owner, KeyState(project, owner, owner, 2, 1, Hash(first), all, [owner, dave])));

        store.Db.ProjectInvitations.Add(new ProjectInvitation { Id = Guid.CreateVersion7(), ProjectId = project, UserId = dave.User.Id, InviterUserId = owner.User.Id });
        await store.Db.SaveChangesAsync(ct);
        Guid[] withDave = [.. all, dave.User.Id];
        await RefusedAsync(403, "a member adds a person", bob, Signed(bob, KeyState(project, owner, bob, 2, 1, Hash(first), withDave, [.. devices, dave])));
        var second = KeyState(project, owner, owner, 2, 1, Hash(first), withDave, [.. devices, dave]);
        await store.Projects.StoreKeysAsync(project, owner.User.Id, Signed(owner, second), ct);

        await store.Db.ProjectMembers.Where(x => x.ProjectId == project && x.UserId == carol.User.Id).ExecuteDeleteAsync(ct);
        Guid[] withoutCarol = [owner.User.Id, bob.User.Id, dave.User.Id];
        TestUser[] left = [owner, bob, dave];
        await RefusedAsync(403, "a member removes another person", bob, Signed(bob, KeyState(project, owner, bob, 3, 2, Hash(second), withoutCarol, left)));
        await RefusedAsync(400, "a person leaves and the keys stay", owner, Signed(owner, KeyState(project, owner, owner, 3, 1, Hash(second), withoutCarol, left)));
        var third = KeyState(project, owner, owner, 3, 2, Hash(second), withoutCarol, left);
        await store.Projects.StoreKeysAsync(project, owner.User.Id, Signed(owner, third), ct);
        await RefusedAsync(409, "the epoch goes back", owner, Signed(owner, KeyState(project, owner, owner, 4, 1, Hash(third), withoutCarol, left)));
    }

    [Fact]
    public async Task TheServerStoresOnlyContentThatItsAuthorSignedForTheCurrentKeysOfTheProject()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var (project, alice, bob) = await TwoPersonProjectAsync(store, ct);
        var id = Guid.CreateVersion7();
        ProjectService.ContentWrite Write(TestUser signer, string kind = "message", Guid? room = null, Guid? item = null, Guid? author = null,
            string? device = null, long version = 1, long keyVersion = 1, long epoch = 1, int nonce = 12, int ciphertext = 20)
        {
            var bytes = JsonSerializer.SerializeToUtf8Bytes(new { roomId = room ?? project, id = item ?? id, kind, version, keyVersion, epoch,
                authorId = author ?? alice.User.Id, deviceId = device ?? alice.Device.Id,
                nonce = Convert.ToBase64String(new byte[nonce]), ciphertext = Convert.ToBase64String(new byte[ciphertext]) }, TestJson.Options);
            return new(0, alice.Device.Id, Convert.ToBase64String(bytes),
                Convert.ToBase64String(signer.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, bytes))));
        }
        foreach (var (status, rule, write) in new (int, string, ProjectService.ContentWrite)[]
        {
            (403, "another key signed the content", Write(bob)),
            (400, "the kind is unknown", Write(alice, kind: "note")),
            (400, "the content is of another project", Write(alice, room: Guid.CreateVersion7())),
            (400, "the content has another id than its place", Write(alice, item: Guid.CreateVersion7())),
            (400, "the content names another author", Write(alice, author: bob.User.Id)),
            (400, "the content names another device", Write(alice, device: bob.Device.Id)),
            (400, "the version is not the next one", Write(alice, version: 2)),
            (400, "the nonce is short", Write(alice, nonce: 8)),
            (400, "the ciphertext is shorter than its tag", Write(alice, ciphertext: 8)),
            (409, "the content is for other keys", Write(alice, keyVersion: 2)),
            (400, "the content is for another epoch", Write(alice, epoch: 2)),
        })
        {
            var refused = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(project, id, alice.User.Id, write, ct));
            Assert.True(status == refused.Status, $"{rule}: {refused.Status} {refused.Message}");
            store.Db.ChangeTracker.Clear();
        }
        Assert.False(await store.Db.ProjectItems.AnyAsync(ct));
        await store.Projects.PutContentAsync(project, id, alice.User.Id, Write(alice), ct);
        Assert.Equal(id, (await store.Db.ProjectItems.SingleAsync(ct)).Id);
    }

    private static byte[] KeyState(Guid project, TestUser owner, TestUser author, long version, long epoch, string previousHash, Guid[] members,
        TestUser[] recipients, string? device = null) => JsonSerializer.SerializeToUtf8Bytes(new
    {
        roomId = project, ownerUserId = owner.User.Id, authorId = author.User.Id, deviceId = device ?? author.Device.Id,
        version, epoch, createdAtMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(), previousHash,
        members = members.ToDictionary(x => x, _ => new { }),
        recipients = recipients.Select(x => new { userId = x.User.Id, deviceId = x.Device.Id, kemCiphertext = "AA==", @sealed = new { nonce = "AA==", ciphertext = "AA==" } }),
        previousKey = (object?)null
    }, TestJson.Options);

    private static ProjectService.ProjectKeyWrite Signed(TestUser author, byte[] state) =>
        new(author.Device.Id, Convert.ToBase64String(state), Convert.ToBase64String(author.Fixture.Sign(Proofs.Tagged("kodosi-room-state-v1"u8, state))));
}
