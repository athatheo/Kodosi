using System.Text.Json;
using Kodosi.Data;
using Kodosi.Plans;
using Kodosi.Security;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;
using Xunit;

namespace Kodosi.HostTests;

[Collection("PostgreSQL")]
public sealed class ProjectTests(PostgresFixture postgres)
{
    [Fact]
    public async Task RenameAndDeletionNotifyMembersInviteesAndSessionViewers()
    {
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner");
        var invitee = await store.UserAsync("invitee");
        await store.BefriendAsync(owner, invitee);
        var projectId = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(projectId, "Before"), TestContext.Current.CancellationToken);
        var invitation = Guid.CreateVersion7();
        await store.Projects.InviteAsync(projectId, owner.User.Id, new(invitation, invitee.User.Id), TestContext.Current.CancellationToken);
        await store.Projects.ResolveInvitationAsync(invitation, invitee.User.Id, true, TestContext.Current.CancellationToken);
        var sessionId = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(sessionId, incarnation, "Terminal", owner.Device.Id, "Host", projectId), TestContext.Current.CancellationToken);
        var socket = new CapturingSocket();
        await using var events = new DeviceConnection(socket, invitee.User.Id, invitee.Device.Id, store.Connections.Relays, TimeProvider.System);
        store.Connections.Register(events);
        await store.Projects.RenameAsync(projectId, owner.User.Id, "After", TestContext.Current.CancellationToken);
        var renamedSurfaces = new[] { await socket.NextSurfaceAsync(), await socket.NextSurfaceAsync() };
        Assert.Contains("projects", renamedSurfaces); Assert.Contains("sessions", renamedSurfaces);
        Assert.Equal("After", (await store.Sessions.ListAsync(invitee.User.Id, invitee.Device.Id, TestContext.Current.CancellationToken)).Single().ProjectName);
        await store.Projects.DeleteAsync(projectId, owner.User.Id, TestContext.Current.CancellationToken);
        var surfaces = new[] { await socket.NextSurfaceAsync(), await socket.NextSurfaceAsync() };
        Assert.Contains("projects", surfaces); Assert.Contains("sessions", surfaces);
        var listed = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(invitee.User.Id, TestContext.Current.CancellationToken), TestJson.Options);
        Assert.Empty(listed.GetProperty("invitations").EnumerateArray());
        Assert.Empty(await store.Sessions.ListAsync(invitee.User.Id, invitee.Device.Id, TestContext.Current.CancellationToken));
        Assert.Null((await store.Sessions.ListAsync(owner.User.Id, owner.Device.Id, TestContext.Current.CancellationToken)).Single().ProjectId);
        Assert.Single(await store.Db.Sessions.ToListAsync(TestContext.Current.CancellationToken));
    }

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
        await store.RefusedAsync(403, alone, () => store.Projects.ClearConversationAsync(notes, owner.User.Id, 0, ct));
        await store.RefusedAsync(403, alone, () => store.Sessions.CreateAsync(owner.User.Id, owner.Approved,
            new(Guid.CreateVersion7(), Guid.CreateVersion7(), "Terminal", owner.Device.Id, "Host", notes), ct));
    }

    [Fact]
    public async Task ProjectCapacityIsEnforcedBeforeAdmissionAndOverflowIsExplicit()
    {
        await using var store = await TestStore.CreateAsync(postgres);
        var viewer = await store.UserAsync("viewer");
        var owners = new List<Guid>();
        for (var i = 0; i < 5; i++) owners.Add((await store.UserAsync($"owner{i}")).User.Id);
        for (var i = 0; i < Limits.MaxVisibleProjects; i++)
        {
            var id = Guid.CreateVersion7();
            store.Db.Projects.Add(new Project { Id = id, OwnerUserId = owners[i % owners.Count], Name = $"Project {i}" });
            store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = id, UserId = viewer.User.Id });
        }
        await store.Db.SaveChangesAsync(TestContext.Current.CancellationToken);
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.CreateAsync(viewer.User.Id, new(Guid.CreateVersion7(), "One more"), TestContext.Current.CancellationToken));
        var result = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(viewer.User.Id, TestContext.Current.CancellationToken), TestJson.Options);
        Assert.Equal(Limits.MaxVisibleProjects, result.GetProperty("projects").GetArrayLength());
        var extra = new Project { Id = Guid.CreateVersion7(), OwnerUserId = owners[0], Name = "Over the limit" };
        store.Db.Projects.Add(extra); store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = extra.Id, UserId = viewer.User.Id });
        await store.Db.SaveChangesAsync(TestContext.Current.CancellationToken);
        result = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(viewer.User.Id, TestContext.Current.CancellationToken), TestJson.Options);
        Assert.Equal(Limits.MaxVisibleProjects, result.GetProperty("projects").GetArrayLength());
        Assert.True(result.GetProperty("projectsTruncated").GetBoolean());
        var visibleId = result.GetProperty("projects")[0].GetProperty("id").GetGuid();
        await store.Projects.RemoveMemberAsync(visibleId, viewer.User.Id, viewer.User.Id, TestContext.Current.CancellationToken);
        result = JsonSerializer.SerializeToElement(await store.Projects.ListAsync(viewer.User.Id, TestContext.Current.CancellationToken), TestJson.Options);
        Assert.False(result.GetProperty("projectsTruncated").GetBoolean());
        Assert.Equal(Limits.MaxVisibleProjects, await store.Db.ProjectMembers.CountAsync(x => x.UserId == viewer.User.Id, TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task InvitationLimitPreservesExistingRequestsAndAllowsDeclining()
    {
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var invitee = await store.UserAsync("invitee");
        await store.BefriendAsync(owner, invitee);
        var otherOwner = await store.UserAsync("other-owner");
        var invitations = new List<ProjectInvitation>();
        for (var i = 0; i < Limits.MaxPendingProjectInvitations; i++)
        {
            var project = new Project { Id = Guid.CreateVersion7(), OwnerUserId = i < 64 ? owner.User.Id : otherOwner.User.Id, Name = "Project" };
            store.Db.Projects.Add(project);
            var invitation = new ProjectInvitation { Id = Guid.CreateVersion7(), ProjectId = project.Id, UserId = invitee.User.Id, InviterUserId = project.OwnerUserId, CreatedAt = DateTimeOffset.UtcNow };
            invitations.Add(invitation); store.Db.ProjectInvitations.Add(invitation);
        }
        var extra = new Project { Id = Guid.CreateVersion7(), OwnerUserId = owner.User.Id, Name = "Another" };
        store.Db.Projects.Add(extra);
        await store.Db.SaveChangesAsync(TestContext.Current.CancellationToken);
        await Assert.ThrowsAsync<ApiException>(() => store.Projects.InviteAsync(extra.Id, owner.User.Id, new(Guid.CreateVersion7(), invitee.User.Id), TestContext.Current.CancellationToken));
        Assert.Equal(Limits.MaxPendingProjectInvitations, await store.Db.ProjectInvitations.CountAsync(TestContext.Current.CancellationToken));
        await store.Projects.ResolveInvitationAsync(invitations[0].Id, invitee.User.Id, false, TestContext.Current.CancellationToken);
        await store.Projects.InviteAsync(extra.Id, owner.User.Id, new(Guid.CreateVersion7(), invitee.User.Id), TestContext.Current.CancellationToken);
        Assert.Equal(Limits.MaxPendingProjectInvitations, await store.Db.ProjectInvitations.CountAsync(TestContext.Current.CancellationToken));
    }
}
