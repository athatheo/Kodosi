using System.Security.Claims;
using Kodosi.Admission;
using Kodosi.Data;
using Kodosi.Friends;
using Kodosi.Projects;
using Kodosi.Security;
using Kodosi.Sessions;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Accounts;

public sealed class AccountService(KodosiDbContext db, ConnectionDirectory connections, DeviceSessions deviceSessions, AccountGate gate, TimeProvider clock)
{
    internal static readonly TimeSpan DeletionMemory = TimeSpan.FromDays(30);

    // The person can change their name on the account page. The tokens that their other devices hold say the old one until they end.
    public async Task FollowNameAsync(User user, ClaimsPrincipal token, CancellationToken ct)
    {
        // A token without the person's profile says nothing about their name.
        if (token.FindFirstValue("preferred_username") is null || CurrentUser.IssuedAt(token) is not { } issued) return;
        if (user.NamedAt >= issued) return;
        var name = CurrentUser.NameOf(token, user.Handle);
        // The time counts for the same name too. Otherwise a token from before it could bring an older name back.
        var followed = await db.Users.Where(x => x.Id == user.Id && (x.NamedAt == null || x.NamedAt < issued))
            .ExecuteUpdateAsync(set => set.SetProperty(x => x.DisplayName, name).SetProperty(x => x.NamedAt, issued), ct);
        if (followed == 0 || name == user.DisplayName) return;
        user.DisplayName = name;
        var friends = await FriendService.FriendsOf(db, user.Id).ToListAsync();
        connections.Notify(friends, "friends");
        connections.Notify(friends, "sessions");
        await ProjectMembership.NotifyProjectsOfAsync(db, connections, user.Id);
    }

    public async Task DeleteSignedInAsync(User user, DateTimeOffset? authenticatedAt, CancellationToken ct)
    {
        var now = clock.GetUtcNow();
        CurrentUser.RequireRecentSignIn(authenticatedAt, now, "Sign in again to delete your account.");
        await DeleteAsync(user, now, ct);
    }

    public async Task ForgetAsync(string issuer, string subject, DateTimeOffset deletedAt, CancellationToken ct)
    {
        if (deletedAt < clock.GetUtcNow() - DeletionMemory) return;
        var user = await db.Users.SingleOrDefaultAsync(x => x.Issuer == issuer && x.Subject == subject, ct);
        if (user is null)
        {
            if (await RememberAsync(issuer, subject, deletedAt, ct)) await db.SaveChangesAsync(ct);
            return;
        }
        using var held = await gate.EnterAsync(user.Id, ct);
        await DeleteAsync(user, deletedAt, ct);
    }

    private async Task DeleteAsync(User user, DateTimeOffset deletedAt, CancellationToken ct)
    {
        var userId = user.Id;
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        if (!await RememberAsync(user.Issuer, user.Subject, deletedAt, ct)) return;
        // A person may have left a project since writing in it. Lock all affected projects
        // in one order before deleting either memberships or messages.
        var locked = await db.Projects.FromSql($"""
            SELECT * FROM projects WHERE "OwnerUserId" = {userId}
                OR "Id" IN (SELECT "ProjectId" FROM project_members WHERE "UserId" = {userId})
                OR "Id" IN (SELECT "ProjectId" FROM project_items WHERE "UserId" = {userId} AND "Kind" = 'message')
            ORDER BY "Id" FOR UPDATE
            """).ToListAsync(ct);
        var ownedProjects = locked.Where(x => x.OwnerUserId == userId).ToArray();
        var purged = await PurgeMessagesAsync(userId, locked, ct);
        await db.Reports.Where(x => x.Username == user.Handle).ExecuteDeleteAsync(ct);
        var friendships = await db.Friendships.Where(x => x.FirstUserId == userId || x.SecondUserId == userId).ToListAsync(ct);
        var owned = await db.Sessions.Where(x => x.OwnerUserId == userId).ToListAsync(ct);
        var viewers = (await SessionAccess.PeopleAsync(db, owned.Select(x => x.Id).ToArray(), ct)).SelectMany(x => x).ToHashSet();
        var joinedProjects = ProjectMembership.ProjectsOf(db, userId, invited: true);
        var projectPeople = await ProjectMembership.People(db, invited: true).Where(x => joinedProjects.Contains(x.ProjectId)).Select(x => x.UserId).Distinct().ToListAsync(ct);
        var memberships = await db.SessionMembers.Where(x => x.UserId == userId).ToListAsync(ct);
        var projectMemberships = await db.ProjectMembers.Where(x => x.UserId == userId).ToListAsync(ct);
        var invitations = await db.ProjectInvitations.Where(x => x.UserId == userId || x.InviterUserId == userId).ToListAsync(ct);
        var devices = await db.Devices.Where(x => x.UserId == userId).ToListAsync(ct);
        var shared = await db.Sessions.UsableBy(db, userId).Where(x => x.OwnerUserId != userId && !x.Ended).ToListAsync(ct);
        var detached = await ProjectService.RemoveProjectsAsync(db, ownedProjects, ct);
        var others = shared.Union(detached.Where(x => x.OwnerUserId != userId)).ToArray();
        db.SessionMembers.RemoveRange(memberships);
        db.Sessions.RemoveRange(owned);
        db.ProjectInvitations.RemoveRange(invitations);
        db.ProjectMembers.RemoveRange(projectMemberships);
        db.Friendships.RemoveRange(friendships);
        db.DeviceLists.RemoveRange(await db.DeviceLists.Where(x => x.UserId == userId).ToListAsync(ct));
        db.Devices.RemoveRange(devices);
        db.Users.Remove(user);
        await SessionAccess.CommitAsync(db, connections, others, ct);
        deviceSessions.Remove(userId);
        foreach (var device in devices) connections.RemoveDevice(userId, device.Id);
        foreach (var session in owned) connections.RemoveSession(session.Id, session.OwnerUserId);
        var people = projectPeople.Where(x => x != userId).ToArray();
        connections.Notify(friendships.Select(x => x.FirstUserId == userId ? x.SecondUserId : x.FirstUserId), "friends");
        connections.Notify(people, "projects");
        foreach (var (projectId, members) in purged) connections.Notify(members, "projectContent", projectId);
        connections.Notify(viewers.Concat(people).Concat(others.Select(x => x.OwnerUserId)).Where(x => x != userId), "sessions");
    }

    private async Task<Dictionary<Guid, Guid[]>> PurgeMessagesAsync(Guid userId, List<Project> locked, CancellationToken ct)
    {
        var surviving = locked.Where(p => p.OwnerUserId != userId && !p.Dosi && !p.Notes && !p.Speech).ToDictionary(p => p.Id);
        if (surviving.Count == 0) return [];
        var ids = surviving.Keys.ToArray();
        var messages = db.ProjectItems.Where(x => x.UserId == userId && x.Kind == "message" && ids.Contains(x.ProjectId));
        var freed = await messages.GroupBy(x => x.ProjectId)
            .Select(g => new { ProjectId = g.Key, Bytes = g.Sum(x => (long)x.Body.Length + x.Signature.Length) }).ToListAsync(ct);
        if (freed.Count == 0) return [];

        await messages.ExecuteDeleteAsync(ct);
        foreach (var item in freed)
        {
            var project = surviving[item.ProjectId];
            project.ContentBytes -= item.Bytes;
            project.ContentSequence = checked(project.ContentSequence + 1);
            project.LastMessagePurgeSequence = project.ContentSequence;
        }
        var changed = freed.Select(x => x.ProjectId).ToArray();
        var people = await ProjectMembership.People(db).Where(x => changed.Contains(x.ProjectId) && x.UserId != userId).ToListAsync(ct);
        return people.GroupBy(x => x.ProjectId).ToDictionary(g => g.Key, g => g.Select(x => x.UserId).ToArray());
    }

    private async Task<bool> RememberAsync(string issuer, string subject, DateTimeOffset deletedAt, CancellationToken ct)
    {
        var known = await db.DeletedAccounts.SingleOrDefaultAsync(x => x.Issuer == issuer && x.Subject == subject, ct);
        if (known is not null && known.DeletedAt >= deletedAt) return false;
        if (known is null) db.DeletedAccounts.Add(new DeletedAccount { Issuer = issuer, Subject = subject, DeletedAt = deletedAt });
        else known.DeletedAt = deletedAt;
        return true;
    }
}
