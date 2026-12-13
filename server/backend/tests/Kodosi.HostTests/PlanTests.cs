using System.Net;
using System.Net.Http.Json;
using System.Text.Json;
using Kodosi.Devices;
using Kodosi.Projects;
using Kodosi.Plans;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;
using Xunit;
using static Kodosi.HostTests.BackendApplication;

namespace Kodosi.HostTests;

public sealed class PlanTests(PostgresFixture postgres)
{
    private static readonly PlanLimits Small = new(Devices: 1, OwnedProjects: 1, ProjectPeople: 2, SharePeople: 1,
        ProjectBytes: PlanCatalog.LeastProjectBytes, Friends: 1, SentFriendRequests: 1, ReceivedFriendRequests: 1);

    private static PlanCatalog Catalog() =>
        PlanCatalog.Of("free", new Dictionary<string, PlanLimits> { ["free"] = Small, ["unlimited"] = PlanLimits.Safety });

    private static async Task<Guid> KeyedProjectAsync(TestStore store, TestUser owner, bool dosi = false, bool notes = false)
    {
        var ct = TestContext.Current.CancellationToken;
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Workspace", dosi, notes), ct);
        var state = JsonSerializer.SerializeToUtf8Bytes(new {
            roomId = project, ownerUserId = owner.User.Id, authorId = owner.User.Id, deviceId = owner.Device.Id,
            version = 1, epoch = 1, createdAtMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(), previousHash = "",
            members = new Dictionary<Guid, object> { [owner.User.Id] = new { } },
            recipients = new[] { new { userId = owner.User.Id, deviceId = owner.Device.Id, kemCiphertext = "AA==", @sealed = new { nonce = "AA==", ciphertext = "AA==" } } },
            previousKey = (object?)null
        }, TestJson.Options);
        await store.Projects.StoreKeysAsync(project, owner.User.Id, new(owner.Device.Id, Convert.ToBase64String(state),
            Convert.ToBase64String(owner.Fixture.Sign(Proofs.Tagged("kodosi-room-state-v1"u8, state)))), ct);
        return project;
    }

    private static ProjectService.ContentWrite Item(TestUser author, Guid project, Guid id, string kind, int ciphertextBytes = 40 * 1024, long expected = 0)
    {
        var bytes = JsonSerializer.SerializeToUtf8Bytes(new { roomId = project, id, kind, version = expected + 1, keyVersion = 1, epoch = 1,
            authorId = author.User.Id, deviceId = author.Device.Id, nonce = Convert.ToBase64String(new byte[12]),
            ciphertext = Convert.ToBase64String(new byte[ciphertextBytes]) }, TestJson.Options);
        return new(expected, author.Device.Id, Convert.ToBase64String(bytes),
            Convert.ToBase64String(author.Fixture.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, bytes))));
    }

    [Fact]
    public async Task APlanLimitsProjectsPeopleAndSharesAndAnotherPlanLetsThemThrough()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob"); var carol = await store.UserAsync("carol");
        await store.BefriendAsync(alice, bob); await store.BefriendAsync(alice, carol);
        store.Plans = Catalog();
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(alice.User.Id, new(project, "Workspace"), ct);
        await store.RefusedAsync(403, "You own 1 project, the most that you can own. Delete a project to make a new one.",
            () => store.Projects.CreateAsync(alice.User.Id, new(Guid.CreateVersion7(), "Second"), ct));
        await store.Projects.InviteAsync(project, alice.User.Id, new(Guid.CreateVersion7(), bob.User.Id), ct);
        await store.RefusedAsync(403, "This project can have at most 2 people, with its open invitations.",
            () => store.Projects.InviteAsync(project, alice.User.Id, new(Guid.CreateVersion7(), carol.User.Id), ct));
        var session = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(alice.User.Id, alice.Approved, new(session, incarnation, "Shell", alice.Device.Id, "Mac", null), ct);
        await store.RefusedAsync(403, "You can share a session with at most 1 person.",
            () => store.Sessions.ShareAsync(session, alice.User.Id, alice.Device.Id, new(incarnation, 1, [bob.User.Id, carol.User.Id]), ct));

        (await store.Db.Users.FindAsync([alice.User.Id], ct))!.Plan = "unlimited"; await store.Db.SaveChangesAsync(ct);
        await store.Projects.CreateAsync(alice.User.Id, new(Guid.CreateVersion7(), "Second"), ct);
        await store.Projects.InviteAsync(project, alice.User.Id, new(Guid.CreateVersion7(), carol.User.Id), ct);
        await store.Sessions.ShareAsync(session, alice.User.Id, alice.Device.Id, new(incarnation, 1, [bob.User.Id, carol.User.Id]), ct);
    }

    [Fact]
    public async Task TheDeviceLimitStopsALinkAndAnApprovalAndARemovedDeviceDoesNotCount()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        store.Plans = Catalog();
        var owner = await store.UserAsync("owner");
        DeviceService.LinkInit Init(DeviceFixture device) =>
            new(device.DeviceId, "New", Convert.ToBase64String(device.SigningKey), DeviceFixture.LinkNonce, DeviceFixture.LinkProof);
        var second = new DeviceFixture(owner.User.Id, "second-device");
        const string full = "This account has 1 device, the most that it can have. Remove a device in Settings on one of your devices, then try again.";
        await store.RefusedAsync(403, full, () => store.Devices.StartLinkAsync(owner.User.Id, Init(second), ct));

        (await store.Db.Users.FindAsync([owner.User.Id], ct))!.Plan = "unlimited"; await store.Db.SaveChangesAsync(ct);
        var link = JsonSerializer.SerializeToElement(await store.Devices.StartLinkAsync(owner.User.Id, Init(second), ct), TestJson.Options);
        (await store.Db.Users.FindAsync([owner.User.Id], ct))!.Plan = null; await store.Db.SaveChangesAsync(ct);
        var some = Convert.ToBase64String(new byte[32]);
        await store.RefusedAsync(403, full, () => store.Devices.ApproveLinkAsync(owner.User.Id, owner.Approved,
            new(link.GetProperty("requestId").GetGuid(), some, some, some, some, some), ct));

        (await store.Db.Devices.FindAsync([owner.Device.Id], ct))!.Revoked = true; await store.Db.SaveChangesAsync(ct);
        await store.Devices.StartLinkAsync(owner.User.Id, Init(new DeviceFixture(owner.User.Id, "third-device")), ct);
    }

    [Fact]
    public async Task TheNotesProjectHoldsOnlyTasksAndRefusesTheOneThatFillsItsOwnSpace()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var alice = await store.UserAsync("alice");
        var project = await KeyedProjectAsync(store, alice, notes: true);
        Task WriteAsync(Guid id, string kind) => store.Projects.PutContentAsync(project, id, alice.User.Id, Item(alice, project, id, kind), ct);
        foreach (var kind in new[] { "message", "repository" })
        {
            var refusal = await Assert.ThrowsAsync<ApiException>(() => WriteAsync(Guid.CreateVersion7(), kind));
            Assert.Equal((400, "Messages and repositories do not go into your notes."), (refusal.Status, refusal.Message));
        }
        Guid[] kept = [Guid.CreateVersion7(), Guid.CreateVersion7()];
        await WriteAsync(kept[0], "task");
        var stored = await store.Db.Projects.SingleAsync(x => x.Id == project, ct);
        stored.ContentBytes = ProjectService.NotesProjectBytes - stored.ContentBytes;
        await store.Db.SaveChangesAsync(ct);
        await WriteAsync(kept[1], "task");
        var full = await Assert.ThrowsAsync<ApiException>(() => WriteAsync(Guid.CreateVersion7(), "task"));
        Assert.Equal<(int, string?, long?)>((403, "project-data", ProjectService.NotesProjectBytes), (full.Status, full.Limit, full.Most));
        store.Db.ChangeTracker.Clear();
        Assert.Equal(kept, await store.Db.ProjectItems.Where(x => x.ProjectId == project).OrderBy(x => x.Sequence).Select(x => x.Id).ToListAsync(ct));
        Assert.False((await store.Db.Projects.SingleAsync(x => x.Id == project, ct)).HistoryTrimmed);
    }

    [Fact]
    public async Task APrivateNotebookCanReadBackALargeMergedWeekWithoutEnlargingSharedProjectItems()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("ana");
        var notes = await KeyedProjectAsync(store, owner, notes: true);
        var project = await KeyedProjectAsync(store, owner);
        var week = Guid.CreateVersion7();
        var merged = Item(owner, notes, week, "task", 300 * 1024);
        await store.Projects.PutContentAsync(notes, week, owner.User.Id, merged, ct);
        var page = JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(notes, owner.User.Id, null, 0, null, null, ct), TestJson.Options);
        Assert.Equal(merged.Body, Assert.Single(page.GetProperty("items").EnumerateArray()).GetProperty("body").GetString());
        var refusal = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(
            project, week, owner.User.Id, Item(owner, project, week, "task", 300 * 1024), ct));
        Assert.Equal(400, refusal.Status);
        var over = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(
            notes, week, owner.User.Id, Item(owner, notes, week, "task", 1024 * 1024), ct));
        Assert.Equal("note-unit", over.Limit);
    }

    [Fact]
    public async Task OnlyPrivateDosiMessagesCanHoldAFullReply()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("ana");
        var dosi = await KeyedProjectAsync(store, owner, dosi: true);
        var ordinary = await KeyedProjectAsync(store, owner);
        var id = Guid.CreateVersion7();
        var reply = Item(owner, dosi, id, "message", 520 * 1024);
        await store.Projects.PutContentAsync(dosi, id, owner.User.Id, reply, ct);
        var page = JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(dosi, owner.User.Id, null, 0, null, null, ct), TestJson.Options);
        Assert.Equal(reply.Body, Assert.Single(page.GetProperty("items").EnumerateArray()).GetProperty("body").GetString());
        foreach (var (project, kind) in new[] { (ordinary, "message"), (dosi, "task"), (dosi, "repository") })
        {
            var other = Guid.CreateVersion7();
            var refusal = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(
                project, other, owner.User.Id, Item(owner, project, other, kind, 64 * 1024), ct));
            Assert.Equal(400, refusal.Status);
        }
        var over = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(
            dosi, id, owner.User.Id, Item(owner, dosi, id, "message", ProjectService.MaximumDosiMessageBytes), ct));
        Assert.Equal("dosi-message", over.Limit);
    }

    [Fact]
    public async Task AReplyLargerThanTheDosiQuotaLeavesExistingMessagesIntact()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        store.Plans = Catalog();
        var owner = await store.UserAsync("ana");
        var dosi = await KeyedProjectAsync(store, owner, dosi: true);
        var first = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(dosi, first, owner.User.Id, Item(owner, dosi, first, "message"), ct);
        var id = Guid.CreateVersion7();
        var full = await Assert.ThrowsAsync<ApiException>(() => store.Projects.PutContentAsync(
            dosi, id, owner.User.Id, Item(owner, dosi, id, "message", 128 * 1024), ct));
        Assert.Equal("project-data", full.Limit);
        store.Db.ChangeTracker.Clear();
        Assert.Equal(first, await store.Db.ProjectItems.Where(x => x.ProjectId == dosi).Select(x => x.Id).SingleAsync(ct));
        Assert.False((await store.Db.Projects.SingleAsync(x => x.Id == dosi, ct)).HistoryTrimmed);
    }

    [Fact]
    public async Task AProjectKeepsItsNewestMessagesInItsSpaceAndRefusesTasksThatFillIt()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        store.Plans = Catalog();
        var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob");
        var project = await KeyedProjectAsync(store, alice);
        Guid[] messages = [Guid.CreateVersion7(), Guid.CreateVersion7(), Guid.CreateVersion7()];
        foreach (var id in messages) await store.Projects.PutContentAsync(project, id, alice.User.Id, Item(alice, project, id, "message"), ct);
        store.Db.ChangeTracker.Clear();
        Assert.Equal(messages[1..], await store.Db.ProjectItems.Where(x => x.ProjectId == project).OrderBy(x => x.Sequence).Select(x => x.Id).ToListAsync(ct));
        var stored = await store.Db.Projects.SingleAsync(x => x.Id == project, ct);
        Assert.True(stored.HistoryTrimmed);
        Assert.Equal(await store.Db.ProjectItems.Where(x => x.ProjectId == project).SumAsync(x => (long)x.Body.Length + x.Signature.Length, ct), stored.ContentBytes);
        Assert.InRange(stored.ContentBytes, 1, PlanCatalog.LeastProjectBytes);
        var page = JsonSerializer.SerializeToElement(await store.Projects.ContentAsync(project, alice.User.Id, null, 0, null, null, ct), TestJson.Options);
        Assert.True(page.GetProperty("historyTrimmed").GetBoolean());
        var note = Guid.CreateVersion7();
        await store.Projects.PutContentAsync(project, note, alice.User.Id, Item(alice, project, note, "task", 5 * 1024), ct);
        await store.Projects.PutContentAsync(project, messages[1], alice.User.Id, Item(alice, project, messages[1], "message", 45 * 1024, expected: 1), ct);
        store.Db.ChangeTracker.Clear();
        Assert.Equal([messages[1]], await store.Db.ProjectItems.Where(x => x.ProjectId == project && x.Kind == "message").Select(x => x.Id).ToListAsync(ct));

        var tasks = await KeyedProjectAsync(store, bob);
        foreach (var id in new[] { Guid.CreateVersion7(), Guid.CreateVersion7() })
            await store.Projects.PutContentAsync(tasks, id, bob.User.Id, Item(bob, tasks, id, "task"), ct);
        var full = Guid.CreateVersion7();
        await store.RefusedAsync(403, "This project is full, because its tasks and repositories use all of its space. Make a new project to continue.",
            () => store.Projects.PutContentAsync(tasks, full, bob.User.Id, Item(bob, tasks, full, "task"), ct));
        store.Db.ChangeTracker.Clear();
        Assert.Equal(2, await store.Db.ProjectItems.CountAsync(x => x.ProjectId == tasks, ct));
        Assert.False((await store.Db.Projects.SingleAsync(x => x.Id == tasks, ct)).HistoryTrimmed);
    }

}
