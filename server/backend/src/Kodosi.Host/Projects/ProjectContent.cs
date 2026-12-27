using System.Text.Json.Serialization;
using Kodosi.Data;
using Kodosi.Devices;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Projects;

// What a project holds: its messages, tasks and repositories, sealed by the members' devices.
public sealed partial class ProjectService
{
    internal const int MaximumItemBytes = 64 * 1024;
    internal const int MaximumDosiMessageBytes = 768 * 1024;
    internal const int MaximumNoteBytes = 1024 * 1024;
    internal const int MaximumSpeechBytes = 8 * 1024;

    public const long DosiProjectBytes = 4 * 1024 * 1024;
    public const long NotesProjectBytes = 256 * 1024 * 1024;

    public async Task<object> ContentAsync(Guid id, Guid userId, string? kind, long after, long? before, int? limit, CancellationToken ct)
    {
        var project = await RequireMemberAsync(id, userId, ct);
        if (after < 0 || before is <= 0 || limit is < 1 or > 200 || kind is not (null or "message" or "task" or "repository"))
            throw ApiException.Invalid("Invalid project history request.");
        var cleared = await db.ClearedConversations.Where(x => x.ProjectId == id && x.UserId == userId).Select(x => x.Position).SingleOrDefaultAsync(ct);
        var query = db.ProjectItems.AsNoTracking().Where(x => x.ProjectId == id && (kind == null || x.Kind == kind)
            && x.Sequence > after && (before == null || x.Position < before) && (x.Kind != "message" || x.Position > cleared));
        var take = limit ?? 100;
        var ordered = before != null ? query.OrderByDescending(x => x.Position) : query.OrderBy(x => x.Sequence);
        var selected = new List<ProjectItem>();
        var bytes = 0;
        var more = false;
        await foreach (var item in ordered.Take(take + 1).AsAsyncEnumerable().WithCancellation(ct))
        {
            if (selected.Count == take || bytes + item.Body.Length + item.Signature.Length > 2 * 1024 * 1024)
            {
                more = true;
                break;
            }
            bytes += item.Body.Length + item.Signature.Length; selected.Add(item);
        }
        return new { sequence = project.ContentSequence, project.LastMessagePurgeSequence, keyVersion = project.KeyVersion, hasMore = more,
            historyTrimmed = project.HistoryTrimmed, clearedPosition = cleared,
            items = selected.OrderBy(x => before != null ? x.Position : x.Sequence).Select(ItemDto) };
    }

    public async Task ClearConversationAsync(Guid id, Guid userId, long position, CancellationToken ct)
    {
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await RequireMemberForUpdateAsync(id, userId, ct);
        RefuseHidden(project);
        if (position < 0 || position > project.ContentSequence) throw ApiException.Invalid("Invalid project position.");
        var cleared = await db.ClearedConversations.SingleOrDefaultAsync(x => x.ProjectId == id && x.UserId == userId, ct);
        if (cleared is null) db.ClearedConversations.Add(new ClearedConversation { ProjectId = id, UserId = userId, Position = position });
        else if (cleared.Position < position) cleared.Position = position;
        else return;
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        connections.Notify([userId], "projectContent", id);
    }

    public async Task MarkUnreadAsync(Guid id, Guid userId, bool unread, CancellationToken ct)
    {
        RefuseHidden(await RequireMemberAsync(id, userId, ct));
        var changed = unread
            ? await db.Database.ExecuteSqlAsync(
                $"INSERT INTO unread_conversations (\"ProjectId\", \"UserId\") VALUES ({id}, {userId}) ON CONFLICT DO NOTHING", ct)
            : await db.UnreadConversations.Where(x => x.ProjectId == id && x.UserId == userId).ExecuteDeleteAsync(ct);
        if (changed > 0) connections.Notify([userId], unread ? "projectUnread" : "projectRead", id);
    }

    private static object ItemDto(ProjectItem item) => new
    { item.Id, item.Kind, item.Version, item.Sequence, item.Position, item.KeyVersion, item.UserId, item.DeviceId, item.CreatedAt,
        body = Convert.ToBase64String(item.Body), signature = Convert.ToBase64String(item.Signature) };

    public async Task<object> PutContentAsync(Guid id, Guid itemId, ApprovedDevice device, ContentWrite request, CancellationToken ct)
    {
        var (body, signature, content) = await ReadContentAsync(id, itemId, device, request, ct);
        var (userId, kind) = (device.UserId, content.Kind);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await RequireMemberForUpdateAsync(id, userId, ct);
        if (project.Notes && kind != "task") throw ApiException.Invalid("Messages and repositories do not go into your notes.");
        if (project.Speech && (kind != "task" || itemId != id || body.Length > MaximumSpeechBytes))
            throw ApiException.Invalid("Invalid speech settings.");
        var existing = await db.ProjectItems.SingleOrDefaultAsync(x => x.ProjectId == id && x.Id == itemId, ct);
        if (existing is not null && existing.Body.AsSpan().SequenceEqual(body) && existing.Signature.AsSpan().SequenceEqual(signature))
        {
            // Who sends it again did not hear that it is here, so the others may not have heard of it either.
            connections.Notify(await MemberIdsAsync(id, ct), "projectContent", id, existing.Sequence);
            return ItemDto(existing);
        }
        await RequireCurrentAsync(project, existing, content, request.ExpectedVersion, ct);
        project.ContentBytes = await MakeRoomAsync(project, existing, content, (long)body.Length + signature.Length, ct);
        project.ContentSequence = checked(project.ContentSequence + 1);
        var item = existing ?? new ProjectItem { ProjectId = id, Id = itemId, Position = project.ContentSequence, CreatedAt = clock.GetUtcNow() };
        item.Kind = kind; item.Version = content.Version; item.KeyVersion = content.KeyVersion;
        item.Sequence = project.ContentSequence; item.Body = body; item.Signature = signature;
        item.UserId = userId; item.DeviceId = device.Id;
        if (existing is null) db.ProjectItems.Add(item);
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        connections.Notify(await MemberIdsAsync(id, CancellationToken.None), "projectContent", id, item.Sequence);
        return ItemDto(item);
    }

    private async Task<(byte[] Body, byte[] Signature, ContentBody Content)> ReadContentAsync(Guid id, Guid itemId, ApprovedDevice device, ContentWrite request,
        CancellationToken ct)
    {
        var userId = device.UserId;
        if (device.Id != request.DeviceId) throw ApiException.Forbidden("The device that sends the project content must sign it.");
        var ownerProject = request.Body?.Length >= System.Buffers.Text.Base64.GetMaxEncodedToUtf8Length(MaximumItemBytes)
            ? await db.Projects.Where(p => p.Id == id && p.OwnerUserId == userId)
                .Select(p => new { p.Notes, p.Dosi }).SingleOrDefaultAsync(ct)
            : null;
        var (limit, quota) = ownerProject switch
        {
            { Notes: true } => (MaximumNoteBytes, "note-unit"),
            { Dosi: true } => (MaximumDosiMessageBytes, "dosi-message"),
            _ => (MaximumItemBytes, null)
        };
        var body = Limits.Base64(request.Body, "Project content", limit, quota);
        var signature = Limits.Base64(request.Signature, "Content signature", IdentityWireFormat.MlDsa65SignatureLength);
        if (!SignatureVerifier.Verify(device.SigningPublicKey, Proofs.Tagged(DomainTags.ProjectContentV1, body), signature))
            throw ApiException.Forbidden("Invalid project content signature.");
        var content = ReadBody<ContentBody>(body);
        if (ownerProject is { Dosi: true } && body.Length > MaximumItemBytes && content.Kind != "message")
            throw ApiException.Invalid("Project content is too large.");
        if (content.Kind is not ("message" or "task" or "repository") || content.ProjectId != id
            || content.Id != itemId || content.AuthorId != userId
            || content.DeviceId != device.Id || request.ExpectedVersion < 0 || content.Version != request.ExpectedVersion + 1)
            throw ApiException.Invalid("Invalid project content identity.");
        if (Limits.Base64Length(content.Nonce, "Content nonce", 12) != 12
            || Limits.Base64Length(content.Ciphertext, "Encrypted content", limit) < 16)
            throw ApiException.Invalid("Invalid encrypted project content.");
        return (body, signature, content);
    }

    private async Task RequireCurrentAsync(Project project, ProjectItem? existing, ContentBody content, long expectedVersion, CancellationToken ct)
    {
        if (project.KeyVersion == 0 || content.KeyVersion != project.KeyVersion) throw ApiException.Conflict("Project keys changed; refresh before posting.");
        var epoch = await db.ProjectKeyStates.Where(x => x.ProjectId == project.Id && x.Version == content.KeyVersion).Select(x => x.Epoch).SingleAsync(ct);
        if (content.Epoch != epoch) throw ApiException.Invalid("The content belongs to another project key epoch.");
        if ((existing?.Version ?? 0) != expectedVersion || (existing is not null && existing.Kind != content.Kind))
            throw ApiException.Conflict("This project item changed; refresh before retrying.");
        if (existing is { Kind: "message" } && existing.UserId != content.AuthorId)
            throw ApiException.Forbidden("You can delete only your own messages.");
    }

    // The bytes that the project holds with the new item, after its oldest messages made room for it.
    private async Task<long> MakeRoomAsync(Project project, ProjectItem? existing, ContentBody content, long incoming, CancellationToken ct)
    {
        // Ink blocks and deletion markers count toward the notebook's byte quota, not the shared task limit.
        if (!project.Notes && existing is null && content.Kind != "message"
            && await db.ProjectItems.CountAsync(x => x.ProjectId == project.Id && x.Kind == content.Kind, ct) >= 4096)
            throw ApiException.Conflict("The project has reached its item limit.");
        var planned = (await plans.LimitsAsync(db, project.OwnerUserId, ct)).ProjectBytes;
        long? own = project.Dosi ? DosiProjectBytes : project.Notes ? NotesProjectBytes : null;
        var limitBytes = own is { } space ? Math.Min(planned ?? space, space) : planned;
        if (limitBytes is { } maximum && incoming > maximum)
            throw ApiException.OverLimit("project-data", maximum, "This item is larger than the project's storage limit.");
        var total = project.ContentBytes + incoming - (existing is null ? 0 : (long)existing.Body.Length + existing.Signature.Length);
        return limitBytes is { } most && total > most ? total - await TrimHistoryAsync(project, content.Id, total - most, most, ct) : total;
    }

    private async Task<long> TrimHistoryAsync(Project project, Guid keeping, long excess, long most, CancellationToken ct)
    {
        var removed = new List<Guid>();
        long freed = 0, after = 0;
        while (freed < excess)
        {
            var oldest = await db.ProjectItems.AsNoTracking()
                .Where(x => x.ProjectId == project.Id && x.Kind == "message" && x.Id != keeping && x.Position > after).OrderBy(x => x.Position).Take(64)
                .Select(x => new { x.Id, x.Position, Size = (long)x.Body.Length + x.Signature.Length }).ToListAsync(ct);
            if (oldest.Count == 0)
                throw ApiException.OverLimit("project-data", most, "This project is full, because its tasks and repositories use all of its space. Make a new project to continue.");
            foreach (var message in oldest.TakeWhile(_ => freed < excess))
            {
                removed.Add(message.Id); freed += message.Size; after = message.Position;
            }
        }
        await db.ProjectItems.Where(x => x.ProjectId == project.Id && removed.Contains(x.Id)).ExecuteDeleteAsync(ct);
        project.HistoryTrimmed = true;
        return freed;
    }

    private sealed record ContentBody([property: JsonPropertyName("roomId")] Guid ProjectId, Guid Id, string Kind, long Version, long KeyVersion,
        long Epoch, Guid AuthorId, string DeviceId, string Nonce, string Ciphertext);

    public sealed record ContentWrite(long ExpectedVersion, string DeviceId, string Body, string Signature);
    public sealed record ConversationClear(long Position);
}
