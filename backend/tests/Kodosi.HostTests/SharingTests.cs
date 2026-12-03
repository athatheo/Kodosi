using System.Security.Claims;
using System.Text.Json;
using Kodosi.Data;
using Kodosi.Sessions;
using Kodosi.Security;
using Microsoft.AspNetCore.Http;
using Microsoft.EntityFrameworkCore;
using Xunit;

namespace Kodosi.HostTests;

[Collection("PostgreSQL")]
public sealed class SharingTests(PostgresFixture postgres)
{
    [Fact]
    public async Task TheCatalogListsEverySessionUpToItsLimitAndRefusesRatherThanDropOne()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var viewer = await store.UserAsync("viewer"); var owner = await store.UserAsync("owner");
        void Share()
        {
            var id = Guid.CreateVersion7();
            store.Db.Sessions.Add(new Session { Id = id, IncarnationId = Guid.CreateVersion7(),
                OwnerUserId = owner.User.Id, HostDeviceId = owner.Device.Id, HostName = "Host", Name = "Terminal",
                CreatedAt = DateTimeOffset.UtcNow, ExpiresAt = DateTimeOffset.UtcNow.AddMinutes(2) });
            store.Db.SessionMembers.Add(new SessionMember { SessionId = id, UserId = viewer.User.Id });
        }
        for (var index = 0; index < Limits.SessionCatalog; index++) Share();
        await store.Db.SaveChangesAsync(ct);
        var catalog = await store.Sessions.ListAsync(viewer.User.Id, viewer.Device.Id, ct);
        Assert.Equal(Limits.SessionCatalog, catalog.Count);
        Assert.All(catalog, session => Assert.Equal(new[] { viewer.User.Id }, session.SharedWith));
        Share();
        await store.Db.SaveChangesAsync(ct);
        Assert.Equal(409, (await Assert.ThrowsAsync<ApiException>(() => store.Sessions.ListAsync(viewer.User.Id, viewer.Device.Id, ct))).Status);
    }

    [Fact]
    public async Task ASignedFriendListIsReplacedOnlyFromTheRevisionThatTheDeviceReadAndTheFriendListGivesTheIdentityOfEachFriend()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await Assert.ThrowsAsync<ApiException>(() => store.Friends.SignedListAsync(owner.User.Id, null, ct));
        var signature = Convert.ToBase64String(new byte[IdentityWireFormat.MlDsa65SignatureLength]);
        string Body(byte value) => Convert.ToBase64String([value]);
        await store.Friends.ReplaceSignedListAsync(owner.User.Id, new(0, 1, Body(1), signature), ct);
        var stale = await Assert.ThrowsAsync<ApiException>(() => store.Friends.ReplaceSignedListAsync(owner.User.Id, new(0, 2, Body(2), signature), ct));
        Assert.Equal(409, stale.Status);
        await Assert.ThrowsAsync<ApiException>(() => store.Friends.ReplaceSignedListAsync(owner.User.Id, new(1, 1, Body(2), signature), ct));
        Assert.Equal(400, (await Assert.ThrowsAsync<ApiException>(() => store.Friends.ReplaceSignedListAsync(owner.User.Id, new(1, 3, Body(3), signature), ct))).Status);
        await store.Friends.ReplaceSignedListAsync(owner.User.Id, new(1, 2, Body(2), signature), ct);
        IEnumerable<string?> Bodies(object stored) => JsonSerializer.SerializeToElement(stored, TestJson.Options).GetProperty("lists").EnumerateArray().Select(x => x.GetProperty("body").GetString());
        var list = JsonSerializer.SerializeToElement(await store.Friends.SignedListAsync(owner.User.Id, null, ct), TestJson.Options);
        Assert.Equal(2, list.GetProperty("revision").GetInt64());
        Assert.Equal([Body(1), Body(2)], Bodies(list));
        Assert.Equal([Body(2)], Bodies(await store.Friends.SignedListAsync(owner.User.Id, 1, ct)));
        Assert.Empty(Bodies(await store.Friends.SignedListAsync(owner.User.Id, 2, ct)));
        await Assert.ThrowsAsync<ApiException>(() => store.Friends.SignedListAsync(friend.User.Id, null, ct));
        await store.BefriendAsync(owner, friend);
        var listed = Assert.Single(JsonSerializer.SerializeToElement(await store.Friends.ListAsync(owner.User.Id, ct), TestJson.Options).EnumerateArray());
        Assert.Equal(friend.User.IdentityIncarnationId, listed.GetProperty("identityIncarnationId").GetGuid());
    }

    [Fact]
    public async Task AccountDeleteNeedsARecentSignInAndRemovesTheAccountFromEveryOtherAccount()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var (mine, theirs, project) = (Guid.CreateVersion7(), Guid.CreateVersion7(), Guid.CreateVersion7());
        var (mineIncarnation, theirIncarnation) = (Guid.CreateVersion7(), Guid.CreateVersion7());
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Project"), ct);
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(mine, mineIncarnation, "Mine", owner.Device.Id, "Host", null), ct);
        await store.Sessions.CreateAsync(friend.User.Id, friend.Approved, new(theirs, theirIncarnation, "Theirs", friend.Device.Id, "Host", null), ct);
        await store.Sessions.ShareAsync(mine, owner.User.Id, owner.Device.Id, new(mineIncarnation, 1, [friend.User.Id]), ct);
        await store.Sessions.ShareAsync(theirs, friend.User.Id, friend.Device.Id, new(theirIncarnation, 1, [owner.User.Id]), ct);
        var signature = Convert.ToBase64String(new byte[IdentityWireFormat.MlDsa65SignatureLength]);
        await store.Friends.ReplaceSignedListAsync(owner.User.Id, new(0, 1, Convert.ToBase64String([1]), signature), ct);
        var linking = new DeviceFixture(owner.User.Id, "second-device");
        await store.Devices.StartLinkAsync(owner.User.Id,
            new(linking.DeviceId, "Second", Convert.ToBase64String(linking.SigningKey), DeviceFixture.LinkNonce, DeviceFixture.LinkProof), ct);
        await Assert.ThrowsAsync<ApiException>(() => store.Accounts.DeleteSignedInAsync(owner.User, null, ct));
        await Assert.ThrowsAsync<ApiException>(() => store.Accounts.DeleteSignedInAsync(owner.User, DateTimeOffset.UtcNow.AddHours(-1), ct));
        Assert.Equal(2, await store.Db.Users.CountAsync(ct));
        await store.Accounts.DeleteSignedInAsync(owner.User, DateTimeOffset.UtcNow.AddMinutes(-1), ct);
        store.Db.ChangeTracker.Clear();
        Assert.Equal(friend.User.Id, (await store.Db.Users.SingleAsync(ct)).Id);
        Assert.Equal(friend.Device.Id, (await store.Db.Devices.SingleAsync(ct)).Id);
        var kept = await store.Db.Sessions.SingleAsync(ct);
        Assert.Equal(theirs, kept.Id); Assert.Equal(3, kept.AuthorizationRevision);
        Assert.Empty(await store.Db.SessionMembers.ToListAsync(ct));
        Assert.Empty(await store.Db.Friendships.ToListAsync(ct));
        Assert.Empty(await store.Db.Projects.ToListAsync(ct));
        Assert.Empty(await store.Db.FriendLists.ToListAsync(ct));
        Assert.Empty(await store.Db.DeviceLinks.ToListAsync(ct));
        Assert.Empty(await store.Db.DeviceLists.Where(x => x.UserId == owner.User.Id).ToListAsync(ct));
    }

    [Fact]
    public async Task TheCatalogTheAccessCheckAndTheAudienceOfEachSessionAgree()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend"); var member = await store.UserAsync("member");
        var invitee = await store.UserAsync("invitee"); var stranger = await store.UserAsync("stranger");
        foreach (var other in new[] { friend, member, invitee }) await store.BefriendAsync(owner, other);
        var project = new Project { Id = Guid.CreateVersion7(), Name = "Project", OwnerUserId = owner.User.Id };
        store.Db.Projects.Add(project);
        store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = project.Id, UserId = member.User.Id });
        store.Db.ProjectInvitations.Add(new ProjectInvitation { Id = Guid.CreateVersion7(), ProjectId = project.Id, UserId = invitee.User.Id,
            InviterUserId = owner.User.Id, CreatedAt = DateTimeOffset.UtcNow });
        await store.Db.SaveChangesAsync(ct);
        async Task<Guid> SessionAsync(Guid? projectId)
        {
            var id = Guid.CreateVersion7();
            await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, Guid.CreateVersion7(), "Terminal", owner.Device.Id, "Host", projectId), ct);
            return id;
        }
        var shared = await SessionAsync(null); var inProject = await SessionAsync(project.Id); var alone = await SessionAsync(null);
        var incarnation = (await store.Db.Sessions.AsNoTracking().SingleAsync(x => x.Id == shared, ct)).IncarnationId;
        await store.Sessions.ShareAsync(shared, owner.User.Id, owner.Device.Id, new(incarnation, 1, [friend.User.Id]), ct);
        var expected = new Dictionary<Guid, Guid[]>
        {
            [shared] = [owner.User.Id, friend.User.Id], [inProject] = [owner.User.Id, member.User.Id], [alone] = [owner.User.Id],
        };
        var audiences = await SessionAccess.PeopleAsync(store.Db, expected.Keys.ToArray(), ct);
        foreach (var (session, people) in expected)
        {
            Assert.Equal(people.Order(), (await SessionAccess.PeopleAsync(store.Db, session, ct)).Order());
            Assert.Equal(people.Order(), audiences[session].Order());
        }
        foreach (var person in new[] { owner, friend, member, invitee, stranger })
        {
            var mine = expected.Where(x => x.Value.Contains(person.User.Id)).Select(x => x.Key).Order().ToArray();
            Assert.Equal(mine, (await store.Sessions.ListAsync(person.User.Id, person.Device.Id, ct)).Select(x => x.Id).Order().ToArray());
            foreach (var session in expected.Keys)
            {
                var allowed = true;
                try { await store.Sessions.AuthorizedAsync(session, person.User.Id, ct); }
                catch (ApiException) { allowed = false; }
                Assert.Equal(mine.Contains(session), allowed);
            }
        }
    }

    [Fact]
    public async Task DosisSessionIsItsOwnersAloneOneForEachComputerOutsideTheSessionLimitAndTakesNoChanges()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Project"), ct);
        var history = await store.KeyProjectAsync(project);
        for (var index = 0; index < Limits.MaxSessionsPerUser; index++)
            store.Db.Sessions.Add(new Session { Id = Guid.CreateVersion7(), IncarnationId = Guid.CreateVersion7(), OwnerUserId = owner.User.Id,
                HostDeviceId = owner.Device.Id, HostName = "Host", Name = "Terminal", CreatedAt = DateTimeOffset.UtcNow, ExpiresAt = DateTimeOffset.UtcNow.AddMinutes(2) });
        await store.Db.SaveChangesAsync(ct);
        Task<SessionService.SessionDto> DosiAsync(Guid id, Guid incarnation, Guid? inProject = null, Guid? restored = null) =>
            store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Dosi", owner.Device.Id, "Host", inProject, restored, Dosi: true), ct);
        Assert.Equal(400, (await Assert.ThrowsAsync<ApiException>(() => DosiAsync(Guid.CreateVersion7(), Guid.CreateVersion7(), project))).Status);
        Assert.Equal(400, (await Assert.ThrowsAsync<ApiException>(() => DosiAsync(Guid.CreateVersion7(), Guid.CreateVersion7(), null, Guid.CreateVersion7()))).Status);
        var first = Guid.CreateVersion7(); var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await DosiAsync(first, Guid.CreateVersion7());
        Assert.True((await DosiAsync(id, incarnation)).Dosi);
        Assert.True((await store.Db.Sessions.AsNoTracking().SingleAsync(x => x.Id == first, ct)).Ended);

        var listed = await store.Sessions.ListAsync(owner.User.Id, owner.Device.Id, ct);
        Assert.Equal(id, Assert.Single(listed, session => session.Dosi).Id);
        Assert.Equal(Limits.MaxSessionsPerUser + 1, listed.Count);
        Assert.Equal(404, (await Assert.ThrowsAsync<ApiException>(() => store.Sessions.AuthorizedAsync(id, friend.User.Id, ct))).Status);
        Assert.DoesNotContain(await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, ct), session => session.Id == id);

        var signature = Convert.ToBase64String(new byte[IdentityWireFormat.MlDsa65SignatureLength]);
        foreach (var change in new Func<Task>[]
        {
            () => store.Sessions.RenameAsync(id, owner.User.Id, new(incarnation, 1, "Other"), ct),
            () => store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, 1, [friend.User.Id]), ct),
            () => store.Sessions.AttachAsync(id, owner.User.Id, owner.Approved, new(incarnation, project, owner.ProjectChoice(id, incarnation, project, 1, history)), ct),
            () => store.Sessions.HideAsync(id, owner.User.Id, new(incarnation), ct),
            () => store.Sessions.MarkUnreadAsync(id, owner.User.Id, true, ct),
            () => store.Sessions.RequestCloseAsync(id, owner.User.Id, owner.Approved, new(incarnation, owner.Device.Id, signature), ct),
        })
            Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(change)).Status);
        Assert.Equal([owner.User.Id], await SessionAccess.PeopleAsync(store.Db, id, ct));
    }

    [Fact]
    public async Task ProjectMembershipGrantsOnlySessionsSharedWithThatProject()
    {
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var project = new Project { Id = Guid.CreateVersion7(), Name = "Project", OwnerUserId = owner.User.Id };
        store.Db.Projects.Add(project); store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = project.Id, UserId = friend.User.Id }); await store.Db.SaveChangesAsync(TestContext.Current.CancellationToken);
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", project.Id), TestContext.Current.CancellationToken);
        Assert.Single(await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, TestContext.Current.CancellationToken));
        Assert.Equal(id, (await store.Sessions.AuthorizedAsync(id, friend.User.Id, TestContext.Current.CancellationToken)).Id);
        var privateId = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(privateId, Guid.CreateVersion7(), "Private", owner.Device.Id, "Host", null), TestContext.Current.CancellationToken);
        await Assert.ThrowsAsync<ApiException>(() => store.Sessions.AuthorizedAsync(privateId, friend.User.Id, TestContext.Current.CancellationToken));
        await store.Projects.RemoveMemberAsync(project.Id, owner.User.Id, friend.User.Id, TestContext.Current.CancellationToken);
        store.Db.ChangeTracker.Clear();
        Assert.Empty(await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, TestContext.Current.CancellationToken));
        Assert.Equal(2, (await store.Sessions.ListAsync(owner.User.Id, owner.Device.Id, TestContext.Current.CancellationToken)).Count);

    }

    [Fact]
    public async Task AProjectSessionGoesOnlyToTheFriendsOfItsOwnerInTheProject()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var alice = await store.UserAsync("alice"); var bob = await store.UserAsync("bob");
        await store.BefriendAsync(owner, alice); await store.BefriendAsync(owner, bob);
        var project = new Project { Id = Guid.CreateVersion7(), Name = "Project", OwnerUserId = owner.User.Id };
        store.Db.Projects.Add(project);
        store.Db.ProjectMembers.AddRange(new ProjectMember { ProjectId = project.Id, UserId = alice.User.Id }, new ProjectMember { ProjectId = project.Id, UserId = bob.User.Id });
        await store.Db.SaveChangesAsync(ct);
        var session = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(alice.User.Id, alice.Approved, new(session, Guid.CreateVersion7(), "Terminal", alice.Device.Id, "Host", project.Id), ct);
        async Task<bool> UsesAsync(TestUser person)
        {
            try { await store.Sessions.AuthorizedAsync(session, person.User.Id, ct); return true; }
            catch (ApiException) { return false; }
        }
        Task<long> RevisionAsync() => store.Db.Sessions.AsNoTracking().Where(x => x.Id == session).Select(x => x.AuthorizationRevision).SingleAsync(ct);
        Assert.True(await UsesAsync(owner));
        Assert.False(await UsesAsync(bob));
        Assert.Empty(await store.Sessions.ListAsync(bob.User.Id, bob.Device.Id, ct));
        var before = await RevisionAsync();
        await store.BefriendAsync(alice, bob);
        Assert.True(await UsesAsync(bob));
        Assert.True(await RevisionAsync() > before);
        before = await RevisionAsync();
        await store.Friends.MutateAsync(bob.User.Id, alice.User.Handle, "remove", ct);
        Assert.False(await UsesAsync(bob));
        Assert.True(await RevisionAsync() > before);
    }

    [Fact]
    public async Task ASessionOfAProjectIsSharedAndLeftOnlyThroughItsProjectAndAnOwnerNeitherLeavesNorSharesWithThemself()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var project = new Project { Id = Guid.CreateVersion7(), Name = "Project", OwnerUserId = owner.User.Id };
        store.Db.Projects.Add(project);
        store.Db.ProjectMembers.Add(new ProjectMember { ProjectId = project.Id, UserId = friend.User.Id });
        await store.Db.SaveChangesAsync(ct);
        async Task<(Guid Id, Guid Incarnation, long Revision)> SessionAsync(Guid? inProject)
        {
            var (id, incarnation) = (Guid.CreateVersion7(), Guid.CreateVersion7());
            var made = await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", inProject), ct);
            return (id, incarnation, made.AuthorizationRevision);
        }
        var own = await SessionAsync(null);
        var shared = await SessionAsync(project.Id);

        await store.RefusedAsync(400, () => store.Sessions.CreateAsync(owner.User.Id, owner.Approved,
            new(own.Id, own.Incarnation, "Terminal", owner.Device.Id, "Host", null, RestoredFrom: own.Id), ct));
        await store.RefusedAsync(400, () => store.Sessions.ShareAsync(own.Id, owner.User.Id, owner.Device.Id, new(own.Incarnation, own.Revision, [owner.User.Id]), ct));
        await store.RefusedAsync(400, () => store.Sessions.LeaveAsync(own.Id, owner.User.Id, new(own.Incarnation, own.Revision), ct));
        await store.RefusedAsync(409, () => store.Sessions.ShareAsync(shared.Id, owner.User.Id, owner.Device.Id, new(shared.Incarnation, shared.Revision, [friend.User.Id]), ct));
        await store.RefusedAsync(409, () => store.Sessions.LeaveAsync(shared.Id, friend.User.Id, new(shared.Incarnation, shared.Revision), ct));
        Assert.Empty(await store.Db.SessionMembers.AsNoTracking().ToListAsync(ct));
        Assert.Equal([own.Id, shared.Id], (await store.Sessions.ListAsync(owner.User.Id, owner.Device.Id, ct)).Select(x => x.Id).Order());
        Assert.Equal([shared.Id], (await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, ct)).Select(x => x.Id));
    }

    [Fact]
    public async Task RevocationIsCurrentStateAndOldGrantCannotResurrectIt()
    {
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", null), TestContext.Current.CancellationToken);
        var shared = await store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, 1, [friend.User.Id]), TestContext.Current.CancellationToken);
        Assert.Equal(2, shared.AuthorizationRevision);
        await store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, shared.AuthorizationRevision, []), TestContext.Current.CancellationToken);
        var error = await Assert.ThrowsAsync<ApiException>(() => store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, 1, [friend.User.Id]), TestContext.Current.CancellationToken));
        Assert.Equal(409, error.Status); Assert.Empty(await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, TestContext.Current.CancellationToken));
        await store.Sessions.EndAsync(id, owner.User.Id, owner.Device.Id, incarnation, TestContext.Current.CancellationToken);
        await Assert.ThrowsAsync<ApiException>(() => store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, Guid.CreateVersion7(), "Other", owner.Device.Id, "Host", null), TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task SecondApprovedOwnerDeviceCanEditMetadataButNotSharingAndFriendsCannotEditEither()
    {
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        var second = new DeviceFixture(owner.User.Id, "second-device");
        var init = JsonSerializer.SerializeToElement(await store.Devices.StartLinkAsync(owner.User.Id,
            new(second.DeviceId, "Second", Convert.ToBase64String(second.SigningKey), DeviceFixture.LinkNonce, DeviceFixture.LinkProof), TestContext.Current.CancellationToken), TestJson.Options);
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var cert = second.CertificateBody(owner.Device.Id, now);
        var list = DeviceFixture.ListBody(owner.User.Id, 2, [(owner.Device.Id, owner.Device.Id), (second.DeviceId, owner.Device.Id)], owner.Device.Id, now);
        await store.Devices.ApproveLinkAsync(owner.User.Id, owner.Approved, new(init.GetProperty("requestId").GetGuid(), Convert.ToBase64String(cert),
            owner.Fixture.SignedCertificate(cert), Convert.ToBase64String(list), owner.Fixture.SignedList(list), DeviceFixture.LinkProof), TestContext.Current.CancellationToken);
        await store.BefriendAsync(owner, friend);
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7(); var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Project"), TestContext.Current.CancellationToken);
        var history = await store.KeyProjectAsync(project);
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Original", owner.Device.Id, "Host", null), TestContext.Current.CancellationToken);
        var shared = await store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, 1, [friend.User.Id]), TestContext.Current.CancellationToken);
        var renamed = await store.Sessions.RenameAsync(id, owner.User.Id, new(incarnation, shared.AuthorizationRevision, "Renamed"), TestContext.Current.CancellationToken);
        Assert.Equal("Renamed", renamed.Name);
        Assert.Equal(project, (await store.Sessions.AttachAsync(id, owner.User.Id, owner.Approved,
            new(incarnation, project, owner.ProjectChoice(id, incarnation, project, 1, history)), TestContext.Current.CancellationToken)).ProjectId);
        Assert.Null((await store.Sessions.AttachAsync(id, owner.User.Id, owner.Approved,
            new(incarnation, null, owner.ProjectChoice(id, incarnation, null, 2)), TestContext.Current.CancellationToken)).ProjectId);
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => store.Sessions.ShareAsync(id, owner.User.Id, second.DeviceId,
            new(incarnation, shared.AuthorizationRevision, []), TestContext.Current.CancellationToken))).Status);
        Assert.Equal(404, (await Assert.ThrowsAsync<ApiException>(() => store.Sessions.RenameAsync(id, friend.User.Id,
            new(incarnation, shared.AuthorizationRevision, "Not allowed"), TestContext.Current.CancellationToken))).Status);
        Assert.Equal(404, (await Assert.ThrowsAsync<ApiException>(() => store.Sessions.AttachAsync(id, friend.User.Id, friend.Approved,
            new(incarnation, project, friend.ProjectChoice(id, incarnation, project, 3)), TestContext.Current.CancellationToken))).Status);
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => store.Sessions.CreateAsync(owner.User.Id, owner.Approved,
            new(Guid.CreateVersion7(), Guid.CreateVersion7(), "Elsewhere", second.DeviceId, "Second", null), TestContext.Current.CancellationToken))).Status);
        foreach (var (person, device) in new[] { (owner.User.Id, second.DeviceId), (friend.User.Id, friend.Device.Id) })
            Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() =>
                store.Sessions.EndAsync(id, person, device, incarnation, TestContext.Current.CancellationToken))).Status);
        Assert.False((await store.Db.Sessions.AsNoTracking().SingleAsync(x => x.Id == id, TestContext.Current.CancellationToken)).Ended);
    }

    [Fact]
    public async Task OnlyANewerProjectChoiceThatTheSendingDeviceSignedMovesASession()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner");
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7(); var project = Guid.CreateVersion7();
        await store.Projects.CreateAsync(owner.User.Id, new(project, "Project"), ct);
        var history = await store.KeyProjectAsync(project);
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", null), ct);
        Task<SessionService.SessionDto> Attach(Guid? target, SessionService.ProjectChoiceWrite choice) =>
            store.Sessions.AttachAsync(id, owner.User.Id, owner.Approved, new(incarnation, target, choice), ct);
        var stranger = new DeviceFixture(owner.User.Id, owner.Device.Id);
        var forged = new SessionService.ProjectChoiceWrite(owner.Device.Id, 5,
            Convert.ToBase64String(stranger.Sign(Proofs.SessionProject(owner.User.Id, id, incarnation, project, history, 5, owner.Device.Id))), history);
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => Attach(project, forged))).Status);
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => Attach(project, owner.ProjectChoice(id, incarnation, Guid.CreateVersion7(), 5, history)))).Status);
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => Attach(project, owner.ProjectChoice(id, incarnation, project, 5, history) with { DeviceId = "other" }))).Status);
        Assert.Equal(409, (await Assert.ThrowsAsync<ApiException>(() => Attach(project, owner.ProjectChoice(id, incarnation, project, 5, new string('0', 64))))).Status);
        var moved = await Attach(project, owner.ProjectChoice(id, incarnation, project, 5, history));
        Assert.Equal((project, 5L, owner.Device.Id, history), (moved.ProjectId, moved.ProjectSequence, moved.ProjectChoice?.DeviceId, moved.ProjectChoice?.History));
        Assert.Equal(6, (await Attach(project, owner.ProjectChoice(id, incarnation, project, 6, history))).ProjectSequence);
        var newest = await store.KeyProjectAsync(project, 2);
        Assert.Equal(409, (await Assert.ThrowsAsync<ApiException>(() => Attach(project, owner.ProjectChoice(id, incarnation, project, 7, history)))).Status);
        Assert.Equal(7, (await Attach(project, owner.ProjectChoice(id, incarnation, project, 7, newest))).ProjectSequence);
        Assert.Equal(409, (await Assert.ThrowsAsync<ApiException>(() => Attach(null, owner.ProjectChoice(id, incarnation, null, 7)))).Status);
        await store.Projects.DeleteAsync(project, owner.User.Id, ct);
        store.Db.ChangeTracker.Clear();
        var left = Assert.Single(await store.Sessions.ListAsync(owner.User.Id, owner.Device.Id, ct));
        Assert.Equal((null, 7L, null), (left.ProjectId, left.ProjectSequence, left.ProjectChoice));
    }

    [Fact]
    public async Task ABlockEndsTheFriendshipAndItsSharingAndRefusesFriendRequestsUntilTheUnblock()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend"); var stranger = await store.UserAsync("stranger");
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", null), ct);
        await store.BefriendAsync(owner, friend);
        var revision = (await store.Db.Sessions.AsNoTracking().SingleAsync(x => x.Id == id, ct)).AuthorizationRevision;
        await store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, revision, [friend.User.Id]), ct);
        await store.Friends.MutateAsync(stranger.User.Id, "owner", "send", ct);

        await store.Friends.MutateAsync(owner.User.Id, "friend", "block", ct);
        await store.Friends.MutateAsync(owner.User.Id, "stranger", "block", ct);
        store.Db.ChangeTracker.Clear();
        Assert.False(await store.Friends.AreFriendsAsync(owner.User.Id, friend.User.Id, ct));
        Assert.Empty(await store.Db.Friendships.AsNoTracking().ToListAsync(ct));
        Assert.Empty(await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, ct));
        var blocked = JsonSerializer.SerializeToElement(await store.Friends.BlockedAsync(owner.User.Id, ct), TestJson.Options);
        Assert.Equal(["friend", "stranger"], blocked.EnumerateArray().Select(x => x.GetProperty("handle").GetString()));
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => store.Friends.MutateAsync(friend.User.Id, "owner", "send", ct))).Status);
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => store.Friends.MutateAsync(owner.User.Id, "stranger", "send", ct))).Status);
        var (first, second) = Kodosi.Friends.FriendService.Pair(owner.User.Id, stranger.User.Id);
        store.Db.Friendships.Add(new Friendship { FirstUserId = first, SecondUserId = second, RequestedBy = stranger.User.Id, CreatedAt = DateTimeOffset.UtcNow });
        await store.Db.SaveChangesAsync(ct);
        Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => store.Friends.MutateAsync(owner.User.Id, "stranger", "accept", ct))).Status);
        store.Db.Friendships.RemoveRange(await store.Db.Friendships.ToListAsync(ct));
        await store.Db.SaveChangesAsync(ct);

        await store.Friends.MutateAsync(owner.User.Id, "friend", "unblock", ct);
        await store.Friends.MutateAsync(friend.User.Id, "owner", "send", ct);
        Assert.Single(await store.Db.Friendships.AsNoTracking().ToListAsync(ct));
    }

    [Fact]
    public async Task UserNamesOfStrangersAreLimitedAndAnAccountRefusedInManyIntervalsInARowIsBanned()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var clock = new ManualClock();
        var friends = new Kodosi.Friends.FriendService(store.Db, store.Connections, clock, store.Plans,
            new Kodosi.Friends.NameChecks(store.Db, store.Connections, store.DeviceSessions, clock));
        var prober = await store.UserAsync("prober"); var asker = await store.UserAsync("asker");
        await friends.MutateAsync(asker.User.Id, "prober", "send", ct);
        async Task<int> Refusal(string name, string action = "send") =>
            (await Assert.ThrowsAsync<ApiException>(() => friends.MutateAsync(prober.User.Id, name, action, ct))).Status;

        for (var name = 0; name < Kodosi.Friends.NameChecks.Burst; name++) Assert.Equal(404, await Refusal($"nobody{name}"));
        for (var refusal = 0; refusal < 3 * Kodosi.Friends.NameChecks.RefusedIntervalsBeforeBan; refusal++)
            Assert.Equal(429, await Refusal("nobody", "block"));
        await friends.MutateAsync(prober.User.Id, "asker", "block", ct);
        foreach (var action in new[] { "reject", "cancel", "remove", "unblock" }) await friends.MutateAsync(prober.User.Id, "nobody", action, ct);
        Assert.Equal(404, await Refusal("nobody", "accept"));

        clock.Advance(2 * Kodosi.Friends.NameChecks.Interval);
        Assert.Equal(404, await Refusal("nobody"));
        Assert.Equal(404, await Refusal("nobody"));
        Assert.Equal(429, await Refusal("nobody"));
        for (var interval = 2; interval < Kodosi.Friends.NameChecks.RefusedIntervalsBeforeBan; interval++)
        {
            clock.Advance(Kodosi.Friends.NameChecks.Interval);
            Assert.Equal(404, await Refusal("nobody"));
            Assert.Equal(429, await Refusal("nobody"));
        }
        clock.Advance(Kodosi.Friends.NameChecks.Interval);
        Assert.Equal(404, await Refusal("nobody"));
        Assert.Equal(423, await Refusal("nobody"));
        store.Db.ChangeTracker.Clear();
        var signedIn = new DefaultHttpContext { User = new ClaimsPrincipal(new ClaimsIdentity([new Claim("iss", prober.User.Issuer), new Claim("sub", prober.User.Subject)], "test")) };
        var banned = await Assert.ThrowsAsync<ApiException>(() => new Kodosi.Accounts.CurrentUser(store.Db, clock).GetAsync(signedIn, ct));
        Assert.Equal(ApiException.Banned().Message, banned.Message);
    }

    [Fact]
    public async Task UserNamesComeBackOnTimeAfterTheServerClockStepsBack()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var clock = new ManualClock();
        var friends = new Kodosi.Friends.FriendService(store.Db, store.Connections, clock, store.Plans,
            new Kodosi.Friends.NameChecks(store.Db, store.Connections, store.DeviceSessions, clock));
        var prober = await store.UserAsync("prober");
        async Task<int> Status(string name) =>
            (await Assert.ThrowsAsync<ApiException>(() => friends.MutateAsync(prober.User.Id, name, "send", ct))).Status;
        for (var name = 0; name < Kodosi.Friends.NameChecks.Burst; name++) Assert.Equal(404, await Status($"nobody{name}"));
        clock.Advance(TimeSpan.FromHours(-5));
        Assert.Equal(429, await Status("nobody"));
        clock.Advance(Kodosi.Friends.NameChecks.Interval);
        Assert.Equal(404, await Status("nobody"));
    }

    [Fact]
    public async Task ACheckedFriendRequestSendsNothingAndItsRequestByAccountIdCountsTheUserNameOnce()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var clock = new ManualClock();
        var friends = new Kodosi.Friends.FriendService(store.Db, store.Connections, clock, store.Plans,
            new Kodosi.Friends.NameChecks(store.Db, store.Connections, store.DeviceSessions, clock));
        var asker = await store.UserAsync("asker"); var other = await store.UserAsync("other"); var blocker = await store.UserAsync("blocker");
        await friends.MutateAsync(blocker.User.Id, "asker", "block", ct);
        Task<object> Check(string name) => friends.CheckRequestAsync(asker.User.Id, name, null, ct);
        async Task<int> Refusal(string name) => (await Assert.ThrowsAsync<ApiException>(() => Check(name))).Status;

        var unknown = await Assert.ThrowsAsync<ApiException>(() => Check("nobody"));
        Assert.Equal((404, "No Kodosi account has this user name."), (unknown.Status, unknown.Message));
        Assert.Equal(403, await Refusal("blocker"));
        for (var name = 2; name < Kodosi.Friends.NameChecks.Burst - 1; name++) Assert.Equal(404, await Refusal($"nobody{name}"));
        var person = JsonSerializer.SerializeToElement(await Check("other"), TestJson.Options);
        Assert.Equal((other.User.Id, "other"), (person.GetProperty("userId").GetGuid(), person.GetProperty("handle").GetString()));
        Assert.Empty(await store.Db.Friendships.AsNoTracking().ToListAsync(ct));
        Assert.Equal(429, await Refusal("other"));

        await friends.MutateAsync(asker.User.Id, null, other.User.Id, "send", ct);
        Assert.Single(await store.Db.Friendships.AsNoTracking().ToListAsync(ct));
        await Check("other");
    }

    [Fact]
    public async Task AnUnblockOfAPersonWhoIsNotBlockedTellsTheCallerNothing()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var prober = await store.UserAsync("prober"); await store.UserAsync("stranger");
        var socket = new CapturingSocket();
        await using var events = new Kodosi.TerminalConnections.DeviceConnection(socket, prober.User.Id, prober.Device.Id, store.Connections.Relays, TimeProvider.System);
        store.Connections.Register(events);
        await store.Friends.MutateAsync(prober.User.Id, "stranger", "unblock", ct);
        await store.Friends.MutateAsync(prober.User.Id, "nobody", "unblock", ct);
        store.Connections.Notify([prober.User.Id], "projects");
        Assert.Equal("projects", await socket.NextSurfaceAsync());
    }

    [Fact]
    public async Task AnUnfriendAtTheTimeOfAShareLeavesTheFormerFriendNoAccess()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", null), ct);
        async Task<long> RevisionAsync() => (await store.Db.Sessions.AsNoTracking().SingleAsync(x => x.Id == id, ct)).AuthorizationRevision;
        Task ShareAsync(TestStore actor, long revision) =>
            actor.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, revision, [friend.User.Id]), ct);
        async Task AssertNoAccessAsync()
        {
            Assert.Empty(await store.Db.SessionMembers.AsNoTracking().ToListAsync(ct));
            Assert.Empty(await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, ct));
        }

        await store.BefriendAsync(owner, friend);
        var shareHolds = new PauseAfter("FOR SHARE");
        await using (var sharing = store.Fork(shareHolds))
        await using (var removing = store.Fork())
        {
            var share = ShareAsync(sharing, await RevisionAsync());
            await shareHolds.Reached.Task.WaitAsync(TimeSpan.FromSeconds(10), ct);
            var remove = removing.Friends.MutateAsync(friend.User.Id, "owner", "remove", ct);
            await store.AssertWaitsForALockAsync(remove);
            shareHolds.Release.TrySetResult();
            await share; await remove;
        }
        await AssertNoAccessAsync();

        store.Db.ChangeTracker.Clear();
        await store.BefriendAsync(owner, friend);
        var removeHolds = new PauseAfter("FOR UPDATE");
        await using (var sharing = store.Fork())
        await using (var removing = store.Fork(removeHolds))
        {
            var remove = removing.Friends.MutateAsync(friend.User.Id, "owner", "remove", ct);
            await removeHolds.Reached.Task.WaitAsync(TimeSpan.FromSeconds(10), ct);
            var share = ShareAsync(sharing, await RevisionAsync());
            await store.AssertWaitsForALockAsync(share);
            removeHolds.Release.TrySetResult();
            await remove;
            Assert.Equal(403, (await Assert.ThrowsAsync<ApiException>(() => share)).Status);
        }
        await AssertNoAccessAsync();
    }

    [Fact]
    public async Task AnUnfriendClosesTheOpenViewOfTheFormerFriend()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", null), ct);
        await store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, 1, [friend.User.Id]), ct);
        var viewerSocket = new CapturingSocket();
        await using var host = new Kodosi.TerminalConnections.DeviceConnection(new CapturingSocket(), owner.User.Id, owner.Device.Id, store.Connections.Relays, TimeProvider.System, true);
        await using var viewer = new Kodosi.TerminalConnections.DeviceConnection(viewerSocket, friend.User.Id, friend.Device.Id, store.Connections.Relays, TimeProvider.System);
        store.Connections.Register(host); store.Connections.Register(viewer);
        var session = await store.Db.Sessions.AsNoTracking().SingleAsync(x => x.Id == id, ct);
        store.Connections.Host(host, session);
        var view = Guid.CreateVersion7();
        store.Connections.Open(viewer, view, session);

        await store.Friends.MutateAsync(friend.User.Id, "owner", "remove", ct);
        JsonElement closed;
        do closed = await viewerSocket.NextAsync();
        while (closed.GetProperty("type").GetString() != "closed");
        Assert.Equal((view, 403), (closed.GetProperty("pipe").GetGuid(), closed.GetProperty("status").GetInt32()));
    }

    [Fact]
    public async Task UnfriendRemovesExistingSharesWithoutDeletingSessions()
    {
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner"); var friend = await store.UserAsync("friend");
        await store.BefriendAsync(owner, friend);
        var id = Guid.CreateVersion7(); var incarnation = Guid.CreateVersion7();
        await store.Sessions.CreateAsync(owner.User.Id, owner.Approved, new(id, incarnation, "Terminal", owner.Device.Id, "Host", null), TestContext.Current.CancellationToken);
        await store.Sessions.ShareAsync(id, owner.User.Id, owner.Device.Id, new(incarnation, 1, [friend.User.Id]), TestContext.Current.CancellationToken);
        await store.Friends.MutateAsync(friend.User.Id, "owner", "remove", TestContext.Current.CancellationToken);
        Assert.Empty(await store.Sessions.ListAsync(friend.User.Id, friend.Device.Id, TestContext.Current.CancellationToken));
        Assert.Single(await store.Sessions.ListAsync(owner.User.Id, owner.Device.Id, TestContext.Current.CancellationToken));
        Assert.Equal(3, (await store.Db.Sessions.SingleAsync(TestContext.Current.CancellationToken)).AuthorizationRevision);
    }
}

internal sealed class PauseAfter(string marker) : Microsoft.EntityFrameworkCore.Diagnostics.DbCommandInterceptor
{
    public TaskCompletionSource Reached { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
    public TaskCompletionSource Release { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);

    public override async ValueTask<System.Data.Common.DbDataReader> ReaderExecutedAsync(System.Data.Common.DbCommand command,
        Microsoft.EntityFrameworkCore.Diagnostics.CommandExecutedEventData eventData, System.Data.Common.DbDataReader result, CancellationToken cancellationToken = default)
    {
        if (command.CommandText.Contains(marker, StringComparison.Ordinal) && Reached.TrySetResult()) await Release.Task.WaitAsync(cancellationToken);
        return result;
    }
}
