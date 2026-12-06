using System.Security.Cryptography;
using Kodosi.Data;
using Kodosi.Devices;
using Kodosi.Projects;
using Kodosi.Plans;
using Kodosi.Security;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Sessions;

public sealed class SessionService(KodosiDbContext db, ConnectionDirectory connections, ProjectService projects, TimeProvider clock, PlanCatalog plans)
{
    private static readonly TimeSpan EndedRecordLife = TimeSpan.FromMinutes(2);

    public async Task<Session> AuthorizedAsync(Guid id, Guid userId, CancellationToken ct) =>
        await db.Sessions.Where(x => x.Id == id && !x.Ended).UsableBy(db, userId).SingleOrDefaultAsync(ct) ?? throw ApiException.Missing();

    public async Task<Session> AuthorizedNoTrackingAsync(Guid id, Guid userId, CancellationToken ct) =>
        await db.Sessions.AsNoTracking().Where(x => x.Id == id && !x.Ended).UsableBy(db, userId).SingleOrDefaultAsync(ct) ?? throw ApiException.Missing();

    public async Task<Session> OwnerAsync(Guid id, Guid userId, CancellationToken ct)
    {
        var session = await AuthorizedAsync(id, userId, ct);
        return session.OwnerUserId == userId ? session : throw ApiException.Forbidden("Only the owner can change this session.");
    }

    public async Task<Session> HostAsync(Guid id, Guid userId, string deviceId, CancellationToken ct)
    {
        var session = await OwnerAsync(id, userId, ct);
        return session.HostDeviceId == deviceId ? session : throw ApiException.Forbidden("Only the computer that hosts this session can change it.");
    }

    public async Task<SessionDto> DescribeAsync(Session session, Guid viewer, CancellationToken ct) =>
        (await DescribeAsync(db.Sessions.Where(x => x.Id == session.Id), viewer, 1, ct)).Single();

    public async Task<IReadOnlyList<SessionDto>> ListAsync(Guid userId, string deviceId, CancellationToken ct)
    {
        var usable = SessionAccess.People(db).Where(x => x.UserId == userId).Select(x => x.SessionId);
        var listed = db.Sessions.Where(x => !x.Ended && usable.Contains(x.Id)
            && (x.CloseSignature == null || (x.OwnerUserId == userId && x.HostDeviceId == deviceId)));
        var sessions = await DescribeAsync(listed.Where(x => !x.Dosi), userId, Limits.SessionCatalog + 1, ct);
        if (sessions.Count > Limits.SessionCatalog) throw ApiException.Conflict("There are too many sessions to list.");
        sessions.AddRange(await DescribeAsync(listed.Where(x => x.Dosi), userId, Limits.MaxDevicesPerUser, ct));
        return sessions;
    }

    private async Task<List<SessionDto>> DescribeAsync(IQueryable<Session> sessions, Guid viewer, int most, CancellationToken ct)
    {
        var rows = await (from session in sessions.AsNoTracking()
                          join owner in db.Users on session.OwnerUserId equals owner.Id
                          join project in db.Projects on session.ProjectId equals (Guid?)project.Id into projects
                          from project in projects.DefaultIfEmpty()
                          orderby session.CreatedAt, session.Id
                          select new
                          {
                              Session = session, OwnerName = owner.DisplayName, ProjectName = project == null ? null : project.Name,
                              Hidden = db.HiddenSessions.Any(x => x.SessionId == session.Id && x.UserId == viewer),
                              MarkedUnread = db.UnreadSessions.Any(x => x.SessionId == session.Id && x.UserId == viewer),
                          })
            .Take(most).ToListAsync(ct);
        var people = await SessionAccess.PeopleAsync(db, rows.Select(x => x.Session.Id).ToArray(), ct);
        return rows.Select(row =>
        {
            var session = row.Session;
            var (online, status) = connections.Live(session.Id);
            return new SessionDto(session.Id, session.IncarnationId, session.Name, session.OwnerUserId, row.OwnerName, session.HostDeviceId,
                session.HostName, session.ProjectId, row.ProjectName, people[session.Id].Where(user => user != session.OwnerUserId).ToArray(),
                session.AuthorizationRevision, online, viewer == session.OwnerUserId ? status : SessionStatus.ToOthers(status), session.ProjectSequence,
                session.ProjectSignature is { } signature ? new ProjectChoice(session.ProjectDeviceId!, Convert.ToBase64String(signature), session.ProjectHistory ?? "") : null,
                row.Hidden && !online,
                session.CloseSignature is { } closing ? new CloseRequest(session.CloseUserId!.Value, session.CloseDeviceId!, Convert.ToBase64String(closing)) : null,
                session.RestoredFrom, row.MarkedUnread, session.Dosi);
        }).ToList();
    }

    public async Task<SessionDto> CreateAsync(Guid userId, ApprovedDevice device, CreateSession body, CancellationToken ct)
    {
        Limits.Id(body.Id, "Session ID"); Limits.Id(body.IncarnationId, "Incarnation ID");
        if (body.RestoredFrom == body.Id) throw ApiException.Invalid("A session cannot replace itself.");
        if (body.HostDeviceId != device.Id) throw ApiException.Forbidden("Only the computer that hosts a session can add it.");
        if (body.Dosi && (body.ProjectId is not null || body.RestoredFrom is not null))
            throw ApiException.Invalid("Dosi's session belongs to no project and replaces no session.");
        var existing = await db.Sessions.SingleOrDefaultAsync(x => x.Id == body.Id, ct);
        if (existing is not null)
        {
            if (existing.Ended || existing.Dosi != body.Dosi || existing.OwnerUserId != userId || existing.HostDeviceId != device.Id
                || existing.IncarnationId != body.IncarnationId)
                throw ApiException.Conflict("This session ID is already in use.");
            return await DescribeAsync(existing, userId, ct);
        }
        var live = db.Sessions.Where(x => x.OwnerUserId == userId && !x.Ended && !x.Dosi);
        if (!body.Dosi && await live.CountAsync(x => x.CloseSignature == null, ct) >= Limits.MaxSessionsPerUser)
            throw ApiException.Conflict("You have too many sessions.");
        if (!body.Dosi && await live.CountAsync(ct) >= Limits.MaxLiveSessionsPerUser)
            throw ApiException.Conflict("Too many of your sessions wait to close on offline computers. Remove the computers that do not come back.");
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        if (body.ProjectId is { } projectId) ProjectService.RefuseHidden(await projects.RequireMemberForUpdateAsync(projectId, userId, ct));
        var now = clock.GetUtcNow();
        var replaced = !body.Dosi ? [] : await db.Sessions.Where(x => x.Dosi && !x.Ended && x.OwnerUserId == userId && x.HostDeviceId == device.Id).ToListAsync(ct);
        foreach (var earlier in replaced) End(earlier, now);
        var session = new Session
        {
            Id = body.Id,
            IncarnationId = body.IncarnationId,
            OwnerUserId = userId,
            HostDeviceId = device.Id,
            HostName = Limits.Text(body.HostName, "Host name", 128),
            Name = Limits.Text(body.Name, "Session name", 128),
            RestoredFrom = body.RestoredFrom,
            ProjectId = body.ProjectId,
            Dosi = body.Dosi,
            ExpiresAt = now + EndedRecordLife,
            CreatedAt = now
        };
        db.Sessions.Add(session);
        if (body.RestoredFrom is { } restored)
            db.UnreadSessions.AddRange(await db.UnreadSessions
                .Where(x => x.SessionId == restored && db.Sessions.Any(s => s.Id == restored && s.OwnerUserId == userId && s.HostDeviceId == device.Id))
                .Select(x => new UnreadSession { UserId = x.UserId, SessionId = body.Id }).ToListAsync(ct));
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        foreach (var earlier in replaced) connections.RemoveSession(earlier.Id, userId);
        var described = await DescribeAndNotifyAsync(session, ct);
        await projects.NotifyFriendOnlyAsync(session.ProjectId, described.SharedWith.Append(userId), ct);
        return described;
    }

    public async Task<SessionDto> RenameAsync(Guid id, Guid userId, RenameSession body, CancellationToken ct)
    {
        var session = Ordinary(await OwnerAsync(id, userId, ct)); Match(session, body.IncarnationId, body.ExpectedRevision);
        session.Name = Limits.Text(body.Name, "Session name", 128);
        await db.SaveChangesAsync(ct);
        return await DescribeAndNotifyAsync(session, ct);
    }

    public async Task<SessionDto> AttachAsync(Guid id, Guid userId, ApprovedDevice device, AttachSession body, CancellationToken ct)
    {
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        if (body.ProjectId is { } projectId) ProjectService.RefuseHidden(await projects.RequireMemberForUpdateAsync(projectId, userId, ct));
        var session = Ordinary(await OwnerAsync(id, userId, ct)); Incarnation(session, body.IncarnationId);
        if (body.Choice.History != await ProjectHistoryAsync(body.ProjectId, ct))
            throw ApiException.Conflict("This session's project changed; refresh before retrying.");
        var signature = ProjectSignature(session, device, body);
        var before = await SessionAccess.PeopleAsync(db, id, ct);
        var previous = session.ProjectId;
        if (previous != body.ProjectId) await db.SessionMembers.Where(x => x.SessionId == id).ExecuteDeleteAsync(ct);
        session.ProjectId = body.ProjectId;
        session.ProjectSequence = body.Choice.Sequence; session.ProjectDeviceId = device.Id; session.ProjectSignature = signature;
        session.ProjectHistory = body.Choice.History;
        session.AuthorizationRevision = checked(session.AuthorizationRevision + 1);
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        await SessionAccess.RevokeAsync(db, connections, [session], ct);
        var described = await DescribeAsync(session, userId, ct);
        connections.Notify(before.Concat(described.SharedWith).Append(userId), "sessions");
        if (previous != body.ProjectId)
        {
            await projects.NotifyFriendOnlyAsync(previous, before, ct);
            await projects.NotifyFriendOnlyAsync(body.ProjectId, described.SharedWith.Append(userId), ct);
        }
        return described;
    }

    public async Task<SessionDto> ShareAsync(Guid id, Guid userId, string deviceId, ShareSession body, CancellationToken ct)
    {
        var session = Ordinary(await HostAsync(id, userId, deviceId, ct)); Match(session, body.IncarnationId, body.ExpectedRevision);
        if (session.ProjectId is not null) throw ApiException.Conflict("This session is shared with its project. Remove it from the project to share it with friends.");
        if (body.UserIds is null || body.UserIds.Length > Limits.MaxSessionMembers || body.UserIds.Any(x => x == Guid.Empty || x == userId))
            throw ApiException.Invalid($"Choose up to {Limits.MaxSessionMembers} friends, excluding yourself.");
        var selected = body.UserIds.ToHashSet();
        var most = (await plans.LimitsAsync(db, userId, ct)).SharePeople;
        if (selected.Count > most) throw ApiException.OverLimit("sharePeople", most, $"You can share a session with at most {Limits.Count(most, "person", "people")}.");
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        if (!selected.SetEquals(await LockFriendshipsAsync(userId, [.. selected], ct))) throw ApiException.Forbidden("Share a session only with accepted friends.");
        var existing = await db.SessionMembers.Where(x => x.SessionId == id).ToListAsync(ct);
        if (selected.SetEquals(existing.Select(x => x.UserId))) return await DescribeAsync(session, userId, ct);
        var affected = existing.Select(x => x.UserId).Union(selected).Append(userId).ToArray();
        db.SessionMembers.RemoveRange(existing.Where(x => !selected.Contains(x.UserId)));
        foreach (var recipient in selected.Except(existing.Select(x => x.UserId))) db.SessionMembers.Add(new SessionMember { SessionId = id, UserId = recipient });
        session.AuthorizationRevision = checked(session.AuthorizationRevision + 1);
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        await SessionAccess.RevokeAsync(db, connections, [session], ct);
        connections.Notify(affected, "sessions");
        return await DescribeAsync(session, userId, ct);
    }

    public async Task LeaveAsync(Guid id, Guid userId, LeaveSession body, CancellationToken ct)
    {
        var session = await AuthorizedAsync(id, userId, ct); Match(session, body.IncarnationId, body.ExpectedRevision);
        if (session.OwnerUserId == userId) throw ApiException.Invalid("You cannot leave your own session.");
        if (session.ProjectId is not null) throw ApiException.Conflict("Leave the project to leave its shared sessions.");
        var member = await db.SessionMembers.SingleOrDefaultAsync(x => x.SessionId == id && x.UserId == userId, ct) ?? throw ApiException.Missing();
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        db.SessionMembers.Remove(member);
        session.AuthorizationRevision = checked(session.AuthorizationRevision + 1);
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        await SessionAccess.RevokeAsync(db, connections, [session], ct);
        connections.Notify((await SessionAccess.PeopleAsync(db, id, ct)).Append(userId), "sessions");
    }

    public async Task EndAsync(Guid id, Guid userId, string deviceId, Guid incarnationId, CancellationToken ct)
    {
        var session = await db.Sessions.SingleOrDefaultAsync(x => x.Id == id, ct);
        if (session is null) return;
        if (session.OwnerUserId != userId || session.HostDeviceId != deviceId) throw ApiException.Forbidden();
        Incarnation(session, incarnationId);
        if (session.Ended) return;
        End(session, clock.GetUtcNow());
        await db.SaveChangesAsync(ct);
        connections.RemoveSession(id, session.OwnerUserId);
        await NotifyListsAsync(session, ct);
    }

    public async Task HideAsync(Guid id, Guid userId, HideSession body, CancellationToken ct)
    {
        var session = Ordinary(await AuthorizedAsync(id, userId, ct)); Incarnation(session, body.IncarnationId);
        var hidden = db.HiddenSessions.Where(x => x.SessionId == id && x.UserId == userId);
        if (connections.Live(id).Online || await hidden.AnyAsync(ct)) return;
        db.HiddenSessions.Add(new HiddenSession { UserId = userId, SessionId = id });
        await db.SaveChangesAsync(ct);
        var hostReturnedDuringWrite = connections.Live(id).Online;
        if (hostReturnedDuringWrite) await hidden.ExecuteDeleteAsync(ct);
        else connections.Notify([userId], "sessions");
    }

    public async Task ShowAgainAsync(Guid id, CancellationToken ct)
    {
        var hidden = db.HiddenSessions.Where(x => x.SessionId == id);
        var users = await hidden.Select(x => x.UserId).ToListAsync(ct);
        if (users.Count == 0) return;
        await hidden.ExecuteDeleteAsync(ct);
        connections.Notify(users, "sessions");
    }

    public async Task MarkUnreadAsync(Guid id, Guid userId, bool unread, CancellationToken ct)
    {
        Ordinary(await AuthorizedAsync(id, userId, ct));
        var changed = unread
            ? await db.Database.ExecuteSqlAsync(
                $"INSERT INTO unread_sessions (\"UserId\", \"SessionId\") VALUES ({userId}, {id}) ON CONFLICT DO NOTHING", ct)
            : await db.UnreadSessions.Where(x => x.SessionId == id && x.UserId == userId).ExecuteDeleteAsync(ct);
        if (changed > 0) connections.Notify([userId], "sessions");
    }

    public async Task RequestCloseAsync(Guid id, Guid userId, ApprovedDevice device, RequestClose body, CancellationToken ct)
    {
        var session = Ordinary(await AuthorizedAsync(id, userId, ct)); Incarnation(session, body.IncarnationId);
        if (body.DeviceId != device.Id) throw ApiException.Forbidden("The device that asks to close a session must sign it.");
        var signature = Limits.Base64(body.Signature, "Close signature", IdentityWireFormat.MlDsa65SignatureLength);
        var signed = Proofs.SessionClose(session.OwnerUserId, session.Id, session.IncarnationId, userId, device.Id);
        if (!SignatureVerifier.Verify(device.SigningPublicKey, signed, signature)) throw ApiException.Forbidden("Invalid close signature.");
        var asked = await db.Sessions.Where(x => x.Id == id && x.CloseSignature == null).ExecuteUpdateAsync(x => x
            .SetProperty(s => s.CloseUserId, userId).SetProperty(s => s.CloseDeviceId, device.Id).SetProperty(s => s.CloseSignature, signature), ct);
        if (asked == 0) return;
        await NotifyListsAsync(session, ct);
        connections.TellHost(id);
    }

    public async Task RefuseCloseAsync(Guid id, Guid userId, string deviceId, Guid incarnationId, CancellationToken ct)
    {
        var session = await HostAsync(id, userId, deviceId, ct); Incarnation(session, incarnationId);
        if (session.CloseSignature is null) return;
        session.CloseUserId = null; session.CloseDeviceId = null; session.CloseSignature = null;
        await db.SaveChangesAsync(ct);
        await NotifyListsAsync(session, ct);
    }

    private async Task<List<Guid>> LockFriendshipsAsync(Guid userId, Guid[] people, CancellationToken ct) =>
        (await db.Friendships.FromSql($"""
            SELECT * FROM friendships WHERE "Accepted"
              AND (("FirstUserId" = {userId} AND "SecondUserId" = ANY({people})) OR ("SecondUserId" = {userId} AND "FirstUserId" = ANY({people})))
            FOR SHARE
            """).AsNoTracking().ToListAsync(ct)).Select(x => x.FirstUserId == userId ? x.SecondUserId : x.FirstUserId).ToList();

    private async Task<SessionDto> DescribeAndNotifyAsync(Session session, CancellationToken ct)
    {
        var described = await DescribeAsync(session, session.OwnerUserId, ct);
        connections.Notify(described.SharedWith.Append(described.OwnerUserId), "sessions");
        return described;
    }

    private async Task NotifyListsAsync(Session session, CancellationToken ct)
    {
        var people = await SessionAccess.PeopleAsync(db, session.Id, ct);
        connections.Notify(people, "sessions");
        await projects.NotifyFriendOnlyAsync(session.ProjectId, people, ct);
    }

    private static byte[] ProjectSignature(Session session, ApprovedDevice device, AttachSession body)
    {
        var choice = body.Choice;
        if (choice.DeviceId != device.Id) throw ApiException.Forbidden("The device that sends the project must sign it.");
        if (choice.Sequence <= session.ProjectSequence) throw ApiException.Conflict("This session's project changed; refresh before retrying.");
        var signature = Limits.Base64(choice.Signature, "Project signature", IdentityWireFormat.MlDsa65SignatureLength);
        var signed = Proofs.SessionProject(session.OwnerUserId, session.Id, session.IncarnationId, body.ProjectId, choice.History, choice.Sequence, device.Id);
        return SignatureVerifier.Verify(device.SigningPublicKey, signed, signature) ? signature : throw ApiException.Forbidden("Invalid project signature.");
    }

    private async Task<string> ProjectHistoryAsync(Guid? project, CancellationToken ct)
    {
        if (project is null) return "";
        var newest = await db.ProjectKeyStates.AsNoTracking().Where(x => x.ProjectId == project).OrderByDescending(x => x.Version).Select(x => x.Body).FirstOrDefaultAsync(ct);
        return newest is null ? throw ApiException.Conflict("This session's project changed; refresh before retrying.") : Convert.ToHexStringLower(SHA256.HashData(newest));
    }

    internal static void LeaveProject(Session session)
    {
        session.ProjectId = null;
        session.ProjectDeviceId = null;
        session.ProjectSignature = null;
        session.ProjectHistory = null;
    }

    internal static void End(Session session, DateTimeOffset now)
    {
        session.Ended = true;
        session.ExpiresAt = now + EndedRecordLife;
    }

    private static Session Ordinary(Session session) =>
        session.Dosi ? throw ApiException.Forbidden("Dosi's session takes no changes.") : session;

    internal static void Incarnation(Session session, Guid expected)
    { if (expected == Guid.Empty || session.IncarnationId != expected) throw ApiException.Conflict("This session was replaced."); }
    internal static void Match(Session session, Guid incarnation, long revision)
    { Incarnation(session, incarnation); if (session.AuthorizationRevision != revision) throw ApiException.Conflict("The sharing of this session changed; refresh before retrying."); }

    public sealed record SessionDto(Guid Id, Guid IncarnationId, string Name, Guid OwnerUserId, string OwnerName,
        string HostDeviceId, string HostName, Guid? ProjectId, string? ProjectName, Guid[] SharedWith, long AuthorizationRevision, bool HostOnline,
        SessionStatus? Status, long ProjectSequence, ProjectChoice? ProjectChoice, bool Hidden, CloseRequest? CloseRequest, Guid? RestoredFrom,
        bool MarkedUnread, bool Dosi);
    public sealed record ProjectChoice(string DeviceId, string Signature, string History);
    public sealed record CloseRequest(Guid UserId, string DeviceId, string Signature);
    public sealed record CreateSession(Guid Id, Guid IncarnationId, string Name, string HostDeviceId, string HostName, Guid? ProjectId,
        Guid? RestoredFrom = null, bool Dosi = false);
    public sealed record RenameSession(Guid IncarnationId, long ExpectedRevision, string Name);
    public sealed record AttachSession(Guid IncarnationId, Guid? ProjectId, ProjectChoiceWrite Choice);
    public sealed record ProjectChoiceWrite(string DeviceId, long Sequence, string Signature, string History);
    public sealed record ShareSession(Guid IncarnationId, long ExpectedRevision, Guid[] UserIds);
    public sealed record LeaveSession(Guid IncarnationId, long ExpectedRevision);
    public sealed record HideSession(Guid IncarnationId);
    public sealed record RequestClose(Guid IncarnationId, string DeviceId, string Signature);
}
