using System.Text.Json;
using Kodosi.Data;
using Kodosi.Plans;
using Kodosi.Projects;
using Kodosi.Security;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;
using Xunit;

namespace Kodosi.HostTests;

public sealed class ProjectTests(PostgresFixture postgres)
{
    [Fact]
    public async Task OnlyTheOwnerChangesAProjectAndItsPeopleAndOnlyAFriendOfTheOwnerJoins()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var member = await store.UserAsync("member"); var other = await store.UserAsync("other");
        var late = await store.UserAsync("late"); var stranger = await store.UserAsync("stranger");
        foreach (var friend in new[] { member, other, late }) await store.BefriendAsync(owner, friend);
        await store.BefriendAsync(member, stranger);
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Launch"), ct);
        async Task<Guid> InviteAsync(TestUser inviter, TestUser person)
        {
            var invitation = Guid.CreateVersion7();
            await store.Projects.InviteAsync(project, inviter.User.Id, new(invitation, person.User.Id), ct);
            return invitation;
        }
        await store.Projects.ResolveInvitationAsync(await InviteAsync(owner, member), member.User.Id, true, ct);
        await store.Projects.ResolveInvitationAsync(await InviteAsync(owner, other), other.User.Id, true, ct);
        var pending = await InviteAsync(owner, late);

        await store.RefusedAsync(403, () => store.Projects.RenameAsync(project, member.User.Id, "Mine", ct));
        await store.RefusedAsync(403, () => store.Projects.DeleteAsync(project, member.User.Id, ct));
        await store.RefusedAsync(403, () => InviteAsync(member, stranger));
        await store.RefusedAsync(403, () => store.Projects.RemoveMemberAsync(project, member.User.Id, other.User.Id, ct));
        await store.RefusedAsync(403, () => InviteAsync(owner, stranger));
        await store.RefusedAsync(400, () => store.Projects.RemoveMemberAsync(project, owner.User.Id, owner.User.Id, ct));
        await store.RefusedAsync(409, () => store.Projects.CreateAsync(member.User.Id, new(project, "Launch"), ct));
        await store.RefusedAsync(409, () => store.Projects.CreateAsync(owner.User.Id, new(project, "Another name"), ct));
        await store.Friends.MutateAsync(late.User.Id, "owner", "remove", ct);
        await store.RefusedAsync(403, () => store.Projects.ResolveInvitationAsync(pending, late.User.Id, true, ct));

        var opened = JsonSerializer.SerializeToElement(await store.Projects.OpenAsync(project, owner.User.Id, ct), TestJson.Options);
        Assert.Equal("Launch", opened.GetProperty("project").GetProperty("name").GetString());
        Assert.Equal(["member", "other", "owner"], opened.GetProperty("members").EnumerateArray().Select(x => x.GetProperty("handle").GetString()));
    }

    [Fact]
    public async Task AMemberWhoIsNotAFriendOfASessionsOwnerLearnsOnlyWhoseSessionsWaitForAFriendshipAndHearsOfEachChange()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var ana = await store.UserAsync("ana"); var ben = await store.UserAsync("ben"); var cara = await store.UserAsync("cara");
        await store.BefriendAsync(ana, ben); await store.BefriendAsync(ana, cara);
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(ana.User.Id, new(project, "Launch"), ct);
        foreach (var member in new[] { ben, cara })
        {
            var invitation = Guid.CreateVersion7();
            await store.Projects.InviteAsync(project, ana.User.Id, new(invitation, member.User.Id), ct);
            await store.Projects.ResolveInvitationAsync(invitation, member.User.Id, true, ct);
        }
        async Task<(Guid Id, Guid Incarnation)> StartAsync(string name)
        {
            var (id, incarnation) = (Guid.CreateVersion7(), Guid.CreateVersion7());
            await store.Sessions.CreateAsync(ben.User.Id, ben.Approved, new(id, incarnation, name, ben.Device.Id, "Host", project), ct);
            return (id, incarnation);
        }
        await StartAsync("Build");
        var deploy = await StartAsync("Deploy");
        async Task<string> FriendOnlyAsync(TestUser person) =>
            JsonSerializer.SerializeToElement(await store.Projects.OpenAsync(project, person.User.Id, ct), TestJson.Options).GetProperty("friendOnly").GetRawText();

        Assert.Equal($$"""[{"userId":"{{ben.User.Id}}","terminals":2}]""", await FriendOnlyAsync(cara));
        Assert.Equal("[]", await FriendOnlyAsync(ana));
        Assert.Equal("[]", await FriendOnlyAsync(ben));
        Assert.Empty(await store.Sessions.ListAsync(cara.User.Id, cara.Device.Id, ct));

        var socket = new CapturingSocket();
        await using var events = new DeviceConnection(socket, cara.User.Id, cara.Device.Id, store.Connections.Relays, TimeProvider.System);
        store.Connections.Register(events);
        async Task<int> HeardAsync()
        {
            Assert.Equal(project, (await socket.ChangedAsync("projects")).GetProperty("projectId").GetGuid());
            return JsonSerializer.SerializeToElement(await store.Projects.OpenAsync(project, cara.User.Id, ct), TestJson.Options)
                .GetProperty("friendOnly").EnumerateArray().Sum(x => x.GetProperty("terminals").GetInt32());
        }
        var review = await StartAsync("Review");
        Assert.Equal(3, await HeardAsync());
        await store.Sessions.RequestCloseAsync(review.Id, ben.User.Id, ben.Approved, new(review.Incarnation, ben.Device.Id,
            Convert.ToBase64String(ben.Fixture.Sign(Proofs.SessionClose(ben.User.Id, review.Id, review.Incarnation, ben.User.Id, ben.Device.Id)))), ct);
        store.Db.ChangeTracker.Clear();
        Assert.Equal(2, await HeardAsync());
        await store.Sessions.RefuseCloseAsync(review.Id, ben.User.Id, ben.Device.Id, review.Incarnation, ct);
        Assert.Equal(3, await HeardAsync());
        await store.Sessions.EndAsync(review.Id, ben.User.Id, ben.Device.Id, review.Incarnation, ct);
        Assert.Equal(2, await HeardAsync());
        await store.Sessions.AttachAsync(deploy.Id, ben.User.Id, ben.Approved,
            new(deploy.Incarnation, null, ben.ProjectChoice(deploy.Id, deploy.Incarnation, null, 1)), ct);
        Assert.Equal(1, await HeardAsync());

        await store.BefriendAsync(cara, ben);
        await socket.ChangedAsync("projects");
        Assert.Equal("[]", await FriendOnlyAsync(cara));
        Assert.Single(await store.Sessions.ListAsync(cara.User.Id, cara.Device.Id, ct));
    }

    [Fact]
    public async Task DosiHasOneHiddenProjectThatOnlyItsOwnerUses()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner");
        var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var dosi = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(dosi, "Dosi", Dosi: true), ct);
        await store.Projects.CreateAsync(owner.User.Id, new(dosi, "Dosi", Dosi: true), ct);
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.CreateAsync(owner.User.Id, new(Guid.CreateVersion7(), "Dosi", Dosi: true), ct));
        var listed = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(owner.User.Id, ct), TestJson.Options);
        Assert.Empty(listed.GetProperty("projects").EnumerateArray());
        Assert.Equal(dosi, listed.GetProperty("dosi").GetGuid());
        var other = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(friend.User.Id, ct), TestJson.Options);
        Assert.Equal(JsonValueKind.Null, other.GetProperty("dosi").ValueKind);
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.InviteAsync(dosi, owner.User.Id, new(Guid.CreateVersion7(), friend.User.Id), ct));
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.RenameAsync(dosi, owner.User.Id, "Mine", ct));
        await Assert.ThrowsAsync<ApiException>(() => store.Sessions.CreateAsync(owner.User.Id, owner.Approved,
            new(Guid.CreateVersion7(), Guid.CreateVersion7(), "Terminal", owner.Device.Id, "Host", dosi), ct));
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Launch week"), ct);
        listed = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(owner.User.Id, ct), TestJson.Options);
        Assert.Equal(project, listed.GetProperty("projects").EnumerateArray().Single().GetProperty("id").GetGuid());
    }

    [Fact]
    public async Task SpeechSettingsStayPrivateAndCannotBecomeASharedProject()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner");
        var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var id = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(id, "Speech", Speech: true), ct);
        await store.Projects.CreateAsync(owner.User.Id, new(id, "Speech", Speech: true), ct);
        await store.RefusedAsync(409, "Your speech settings already exist.",
            () => store.Projects.CreateAsync(owner.User.Id, new(Guid.CreateVersion7(), "Speech", Speech: true), ct));
        await store.RefusedAsync(400, "Speech settings must be separate.",
            () => store.Projects.CreateAsync(friend.User.Id, new(Guid.CreateVersion7(), "Both", Dosi: true, Speech: true), ct));
        await store.RefusedAsync(400, "Speech settings must be separate.",
            () => store.Projects.CreateAsync(friend.User.Id, new(Guid.CreateVersion7(), "Both", Notes: true, Speech: true), ct));
        var listed = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(owner.User.Id, ct), TestJson.Options);
        Assert.Empty(listed.GetProperty("projects").EnumerateArray());
        Assert.Equal(id, listed.GetProperty("speech").GetGuid());
        var other = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(friend.User.Id, ct), TestJson.Options);
        Assert.Equal(JsonValueKind.Null, other.GetProperty("speech").ValueKind);
        const string alone = "Your speech settings belong to you alone.";
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.ContentAsync(id, friend.User.Id, null, 0, null, null, ct));
        await store.RefusedAsync(403, alone, () => store.Projects.InviteAsync(id, owner.User.Id, new(Guid.CreateVersion7(), friend.User.Id), ct));
        await store.RefusedAsync(403, alone, () => store.Projects.RenameAsync(id, owner.User.Id, "Shared", ct));
        await store.RefusedAsync(403, alone, () => store.Projects.DeleteAsync(id, owner.User.Id, ct));
        await store.RefusedAsync(403, alone, () => store.Projects.ClearConversationAsync(id, owner.User.Id, 0, ct));
        await store.RefusedAsync(403, alone, () => store.Projects.MarkUnreadAsync(id, owner.User.Id, true, ct));
        await store.RefusedAsync(403, alone, () => store.Sessions.CreateAsync(owner.User.Id, owner.Approved,
            new(Guid.CreateVersion7(), Guid.CreateVersion7(), "Terminal", owner.Device.Id, "Host", id), ct));

        var recovery = new DeviceFixture(owner.User.Id, "0a1b2c3d-4e5f-8a6b-9c7d-0e1f2a3b4c5d");
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var projectKey = new byte[ProjectService.ProjectPublicKeyLength];
        var cert = recovery.CertificateBody(owner.Device.Id, now);
        var list = DeviceFixture.ListBody(owner.User.Id, 2, [(owner.Device.Id, owner.Device.Id), (recovery.DeviceId, owner.Device.Id)], owner.Device.Id, now + 2);
        await store.Devices.AddRecoveryKeyAsync(owner.User.Id, owner.Approved,
            new(Convert.ToBase64String(cert), owner.Fixture.SignedCertificate(cert), Convert.ToBase64String(list), owner.Fixture.SignedList(list),
                Convert.ToBase64String(new byte[64]),
                new(Convert.ToBase64String(projectKey), Convert.ToBase64String(recovery.Sign(Proofs.ProjectRecipient(owner.User.Id, recovery.DeviceId, projectKey))))), ct);

        ProjectService.ProjectKeyWrite KeyWrite(DeviceFixture signer, bool noRecovery, params string[] recipientDevices)
        {
            var body = JsonSerializer.SerializeToUtf8Bytes(new {
                roomId = id, ownerUserId = owner.User.Id, authorId = owner.User.Id, deviceId = signer.DeviceId,
                version = 1, epoch = 1, createdAtMs = now, previousHash = "",
                members = new Dictionary<Guid, object> { [owner.User.Id] = new { } },
                recipients = recipientDevices.Select(d => new { userId = owner.User.Id, deviceId = d, kemCiphertext = "AA==", @sealed = new { nonce = "AA==", ciphertext = "AA==" } }).ToArray(),
                previousKey = (object?)null, noRecovery
            }, TestJson.Options);
            return new(signer.DeviceId, Convert.ToBase64String(body), Convert.ToBase64String(signer.Sign(Proofs.Tagged("kodosi-room-state-v1"u8, body))));
        }

        await store.RefusedAsync(400, "Speech settings cannot include a recovery key.",
            () => store.Projects.StoreKeysAsync(id, owner.User.Id, KeyWrite(owner.Fixture, false, owner.Device.Id), ct));
        await store.RefusedAsync(400, "Speech settings cannot include a recovery key.",
            () => store.Projects.StoreKeysAsync(id, owner.User.Id, KeyWrite(owner.Fixture, true, owner.Device.Id, recovery.DeviceId), ct));
        await store.RefusedAsync(400, "Speech settings cannot include a recovery key.",
            () => store.Projects.StoreKeysAsync(id, owner.User.Id, KeyWrite(recovery, true, owner.Device.Id), ct));
        await store.Projects.StoreKeysAsync(id, owner.User.Id, KeyWrite(owner.Fixture, true, owner.Device.Id), ct);

        ProjectService.ContentWrite SpeechWrite(DeviceFixture signer, Guid itemId, string kind = "task", int cipherBytes = 20)
        {
            var body = JsonSerializer.SerializeToUtf8Bytes(new {
                roomId = id, id = itemId, kind, version = 1, keyVersion = 1, epoch = 1,
                authorId = owner.User.Id, deviceId = signer.DeviceId,
                nonce = Convert.ToBase64String(new byte[12]), ciphertext = Convert.ToBase64String(new byte[cipherBytes])
            }, TestJson.Options);
            return new(0, signer.DeviceId, Convert.ToBase64String(body), Convert.ToBase64String(signer.Sign(Proofs.Tagged("kodosi-room-content-v1"u8, body))));
        }

        await store.RefusedAsync(400, "Invalid speech settings.",
            () => store.Projects.PutContentAsync(id, id, owner.User.Id, SpeechWrite(owner.Fixture, id, kind: "message"), ct));
        var otherItem = Guid.CreateVersion7();
        await store.RefusedAsync(400, "Invalid speech settings.",
            () => store.Projects.PutContentAsync(id, otherItem, owner.User.Id, SpeechWrite(owner.Fixture, otherItem), ct));
        await store.RefusedAsync(400, "Invalid speech settings.",
            () => store.Projects.PutContentAsync(id, id, owner.User.Id, SpeechWrite(owner.Fixture, id, cipherBytes: 7000), ct));
        await store.RefusedAsync(400, "Invalid speech settings.",
            () => store.Projects.PutContentAsync(id, id, owner.User.Id, SpeechWrite(recovery, id), ct));
        await store.Projects.PutContentAsync(id, id, owner.User.Id, SpeechWrite(owner.Fixture, id), ct);
    }

    [Fact]
    public async Task APersonHasOneHiddenNotesProjectThatOnlyTheyUse()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        store.Plans = PlanCatalog.Of("one", new Dictionary<string, PlanLimits> { ["one"] = PlanLimits.Safety with { OwnedProjects = 1 } });
        var owner = await store.UserAsync("owner");
        var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var notes = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(notes, "Notes", Notes: true), ct);
        await store.Projects.CreateAsync(owner.User.Id, new(notes, "Notes", Notes: true), ct);
        await store.RefusedAsync(409, "Your notes already exist.",
            () => store.Projects.CreateAsync(owner.User.Id, new(Guid.CreateVersion7(), "Notes", Notes: true), ct));
        await store.RefusedAsync(400, "A project is Dosi's conversation or your notes, not both.",
            () => store.Projects.CreateAsync(friend.User.Id, new(Guid.CreateVersion7(), "Both", Dosi: true, Notes: true), ct));
        var dosi = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(dosi, "Dosi", Dosi: true), ct);
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Launch week"), ct);
        var listed = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(owner.User.Id, ct), TestJson.Options);
        Assert.Equal(project, listed.GetProperty("projects").EnumerateArray().Single().GetProperty("id").GetGuid());
        Assert.Equal(notes, listed.GetProperty("notes").GetGuid());
        Assert.Equal(dosi, listed.GetProperty("dosi").GetGuid());
        var other = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(friend.User.Id, ct), TestJson.Options);
        Assert.Equal(JsonValueKind.Null, other.GetProperty("notes").ValueKind);
        const string alone = "Your notes belong to you alone.";
        await store.RefusedAsync(403, alone, () => store.Projects.InviteAsync(notes, owner.User.Id, new(Guid.CreateVersion7(), friend.User.Id), ct));
        await store.RefusedAsync(403, alone, () => store.Projects.RenameAsync(notes, owner.User.Id, "Mine", ct));
        await store.RefusedAsync(403, alone, () => store.Projects.DeleteAsync(notes, owner.User.Id, ct));
        await store.RefusedAsync(403, "Dosi's conversation belongs to you alone.", () => store.Projects.DeleteAsync(dosi, owner.User.Id, ct));
        await store.RefusedAsync(403, alone, () => store.Projects.ClearConversationAsync(notes, owner.User.Id, 0, ct));
        await store.RefusedAsync(403, alone, () => store.Sessions.CreateAsync(owner.User.Id, owner.Approved,
            new(Guid.CreateVersion7(), Guid.CreateVersion7(), "Terminal", owner.Device.Id, "Host", notes), ct));
    }

}
