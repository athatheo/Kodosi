using Kodosi.Data;
using Kodosi.Projects;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Sessions;

internal sealed class SessionPerson
{
    public Guid SessionId { get; init; }
    public Guid UserId { get; init; }
}

internal static class SessionAccess
{
    public static IQueryable<SessionPerson> People(KodosiDbContext db) =>
        db.Sessions.Select(x => new SessionPerson { SessionId = x.Id, UserId = x.OwnerUserId })
            .Concat(from session in db.Sessions
                    where !session.Dosi && session.ProjectId == null
                    join member in db.SessionMembers on session.Id equals member.SessionId
                    select new SessionPerson { SessionId = session.Id, UserId = member.UserId })
            .Concat(from session in db.Sessions
                    where !session.Dosi
                    join person in ProjectMembership.People(db) on session.ProjectId equals (Guid?)person.ProjectId
                    where db.Friendships.Any(x => x.Accepted
                        && ((x.FirstUserId == session.OwnerUserId && x.SecondUserId == person.UserId)
                            || (x.FirstUserId == person.UserId && x.SecondUserId == session.OwnerUserId)))
                    select new SessionPerson { SessionId = session.Id, UserId = person.UserId });

    public static IQueryable<Session> InProjectsBetween(KodosiDbContext db, Guid one, Guid other)
    {
        var projectsOfOne = ProjectMembership.ProjectsOf(db, one);
        var projectsOfOther = ProjectMembership.ProjectsOf(db, other);
        return db.Sessions.Where(x => !x.Ended && x.ProjectId != null
            && ((x.OwnerUserId == one && projectsOfOther.Contains(x.ProjectId.Value))
                || (x.OwnerUserId == other && projectsOfOne.Contains(x.ProjectId.Value))));
    }

    public static IQueryable<Session> UsableBy(this IQueryable<Session> sessions, KodosiDbContext db, Guid userId)
    {
        var people = People(db);
        return sessions.Where(session => people.Any(x => x.SessionId == session.Id && x.UserId == userId));
    }

    public static async Task<HashSet<Guid>> PeopleAsync(KodosiDbContext db, Guid sessionId, CancellationToken ct) =>
        await People(db).Where(x => x.SessionId == sessionId).Select(x => x.UserId).ToHashSetAsync(ct);

    public static async Task<ILookup<Guid, Guid>> PeopleAsync(KodosiDbContext db, IReadOnlyCollection<Guid> sessionIds, CancellationToken ct)
    {
        if (sessionIds.Count == 0) return Array.Empty<SessionPerson>().ToLookup(x => x.SessionId, x => x.UserId);
        var people = await People(db).Where(x => sessionIds.Contains(x.SessionId)).Select(x => new { x.SessionId, x.UserId }).Distinct().ToListAsync(ct);
        return people.ToLookup(x => x.SessionId, x => x.UserId);
    }

    public static async Task RevokeAsync(KodosiDbContext db, ConnectionDirectory connections, IReadOnlyCollection<Session> sessions,
        CancellationToken ct, Func<Guid, string, bool>? keepDevice = null)
    {
        foreach (var session in sessions.Where(x => x.Ended)) connections.RemoveSession(session.Id, session.OwnerUserId);
        var live = sessions.Where(x => !x.Ended).Select(x => x.Id).ToArray();
        if (live.Length == 0) return;
        var people = await PeopleAsync(db, live, ct);
        foreach (var id in live)
        {
            var allowed = people[id].ToHashSet();
            connections.Revoke(id, (user, device) => allowed.Contains(user) && (keepDevice?.Invoke(user, device) ?? true));
        }
        var usable = People(db);
        await db.UnreadSessions.Where(x => live.Contains(x.SessionId) && !usable.Any(p => p.SessionId == x.SessionId && p.UserId == x.UserId))
            .ExecuteDeleteAsync(ct);
    }
}
