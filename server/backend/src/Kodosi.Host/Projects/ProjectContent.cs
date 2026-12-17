using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Serialization;
using Kodosi.Data;
using Kodosi.Devices;
using Kodosi.Plans;
using Kodosi.Security;
using Microsoft.EntityFrameworkCore;

namespace Kodosi.Projects;

public sealed partial class ProjectService
{
    private const int MaximumKeyStateBytes = 3 * 1024 * 1024;
    internal const int MaximumItemBytes = 64 * 1024;
    internal const int MaximumDosiMessageBytes = 768 * 1024;
    internal const int MaximumNoteBytes = 1024 * 1024;
    internal const int MaximumSpeechBytes = 8 * 1024;
    private const int KeyHistoryPageBytes = 4 * 1024 * 1024;
    private const int KeyHistoryPageStates = 256;

    public const long DosiProjectBytes = 4 * 1024 * 1024;
    public const long NotesProjectBytes = 256 * 1024 * 1024;
    public const int ProjectPublicKeyLength = 1184 + 32;

    internal const int MaxProjectRecipients = (Limits.MaxDevicesPerUser + 1) * (Limits.MaxProjectMembers + 1);

    internal static (byte[] Key, byte[] Signature) ValidProjectKey(Guid userId, string deviceId, byte[] signingKey, RecipientKeyWrite request)
    {
        var key = Limits.Base64(request.PublicKey, "Project public key", ProjectPublicKeyLength);
        var signature = Limits.Base64(request.Signature, "Project public key signature", IdentityWireFormat.MlDsa65SignatureLength);
        if (key.Length != ProjectPublicKeyLength || !SignatureVerifier.Verify(signingKey, Proofs.ProjectRecipient(userId, deviceId, key), signature))
            throw ApiException.Invalid("Invalid project public key.");
        return (key, signature);
    }

    public async Task RegisterProjectKeyAsync(Guid userId, ApprovedDevice device, RecipientKeyWrite request, CancellationToken ct)
    {
        var (key, signature) = ValidProjectKey(userId, device.Id, device.SigningPublicKey, request);
        var existing = await db.ProjectRecipientKeys.SingleOrDefaultAsync(x => x.DeviceId == device.Id, ct);
        if (existing is not null)
        {
            if (!existing.PublicKey.AsSpan().SequenceEqual(key)) throw ApiException.Conflict("This device already has a different project key.");
            return;
        }
        db.ProjectRecipientKeys.Add(new ProjectRecipientKey { DeviceId = device.Id, UserId = userId, PublicKey = key, Signature = signature });
        await db.SaveChangesAsync(ct);
        await ProjectMembership.NotifyProjectsOfAsync(db, connections, userId, ct);
    }

    public async Task<object> RecipientKeysAsync(Guid caller, Guid userId, CancellationToken ct)
    {
        await devices.RequireRelationAsync(caller, userId, ct);
        var keys = await (from key in db.ProjectRecipientKeys.AsNoTracking()
                          join device in db.Devices on key.DeviceId equals device.Id
                          where key.UserId == userId && !device.Revoked
                          select key).ToListAsync(ct);
        return keys.Select(key => new { key.UserId, key.DeviceId, publicKey = Convert.ToBase64String(key.PublicKey), signature = Convert.ToBase64String(key.Signature) });
    }

    public async Task<object> KeyHistoryAsync(Guid id, Guid userId, long afterVersion, CancellationToken ct)
    {
        var project = await db.Projects.AsNoTracking().SingleOrDefaultAsync(x => x.Id == id, ct) ?? throw ApiException.Missing();
        var members = await MemberIdsAsync(id, ct, invited: true);
        if (!members.Contains(userId)) throw ApiException.Missing();
        if (afterVersion < 0) throw ApiException.Invalid("Invalid project key position.");
        var sizes = await db.ProjectKeyStates.Where(x => x.ProjectId == id && x.Version > afterVersion).OrderBy(x => x.Version)
            .Select(x => new { x.Version, Size = (long)x.Body.Length + x.Signature.Length }).Take(KeyHistoryPageStates).ToListAsync(ct);
        long bytes = 0, last = afterVersion;
        foreach (var state in sizes)
        {
            if (last != afterVersion && bytes + state.Size > KeyHistoryPageBytes) break;
            bytes += state.Size;
            last = state.Version;
        }
        var states = last == afterVersion ? [] : await db.ProjectKeyStates.AsNoTracking()
            .Where(x => x.ProjectId == id && x.Version > afterVersion && x.Version <= last).OrderBy(x => x.Version).ToListAsync(ct);
        return new { ownerUserId = project.OwnerUserId, version = project.KeyVersion, members, states = states.Select(StateDto) };
    }

    private static object StateDto(ProjectKeyState state) => new
    { state.Version, body = Convert.ToBase64String(state.Body), signature = Convert.ToBase64String(state.Signature) };

    public async Task StoreKeysAsync(Guid id, Guid userId, ProjectKeyWrite request, CancellationToken ct)
    {
        var keys = await PrepareKeysAsync(userId, request, ct);
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await RequireMemberForUpdateAsync(id, userId, ct);
        await AppendKeysAsync(project, keys, ct);
        await transaction.CommitAsync(ct);
        connections.Notify(await MemberIdsAsync(id, ct), "projectContent", id);
    }

    private async Task<PreparedKeys?> PrepareKeysAsync(Guid userId, ProjectKeyWrite? request, CancellationToken ct)
    {
        if (request is null) return null;
        var device = await devices.RequireDeviceAsync(userId, request.DeviceId, ct);
        var body = Limits.Base64(request.Body, "Project keys", MaximumKeyStateBytes);
        var signature = Limits.Base64(request.Signature, "Project signature", IdentityWireFormat.MlDsa65SignatureLength);
        if (!SignatureVerifier.Verify(device.SigningPublicKey, Proofs.Tagged(DomainTags.ProjectStateV1, body), signature))
            throw ApiException.Forbidden("Invalid project signature.");
        var state = ReadBody<KeyStateBody>(body);
        if (state.AuthorId != userId || state.DeviceId != device.Id)
            throw ApiException.Conflict("Project keys changed; refresh before retrying.");
        if (state.Recipients.Length == 0 || state.Recipients.Length > MaxProjectRecipients)
            throw ApiException.Invalid("Invalid project recipients.");
        return new PreparedKeys(body, signature, state);
    }

    private async Task AppendKeysAsync(Project project, PreparedKeys? keys, CancellationToken ct)
    {
        if (keys is null)
        {
            if (project.KeyVersion != 0) throw ApiException.Conflict("Refresh the project before changing its members.");
            return;
        }
        var state = keys.State;
        var (version, epoch, userId) = (state.Version, state.Epoch, state.AuthorId);
        if (state.ProjectId != project.Id || state.OwnerUserId != project.OwnerUserId || version != project.KeyVersion + 1)
            throw ApiException.Conflict("Project keys changed; refresh before retrying.");
        var previous = project.KeyVersion == 0 ? null : await db.ProjectKeyStates.AsNoTracking().SingleAsync(x => x.ProjectId == project.Id && x.Version == project.KeyVersion, ct);
        HashSet<Guid> oldMembers = previous is null ? [] : ReadBody<KeyStateBody>(previous.Body).Members.Keys.ToHashSet();
        var members = state.Members.Keys.ToHashSet();
        var people = await MemberIdsAsync(project.Id, ct, invited: true);
        var deleted = members.Except(people).ToArray();
        if (!members.IsSupersetOf(people) || !oldMembers.IsSupersetOf(deleted)
            || (deleted.Length != 0 && await db.Users.AnyAsync(x => deleted.Contains(x.Id), ct)))
            throw ApiException.Conflict("Project membership changed; refresh before retrying.");
        if (members.Count > PlanLimits.Safety.ProjectPeople) throw TooManyPeople(PlanLimits.Safety.ProjectPeople);
        if (previous is null)
        {
            if (userId != project.OwnerUserId || epoch != 1 || state.PreviousHash != "")
                throw ApiException.Invalid("The project owner must create its first keys.");
        }
        else
        {
            if (state.PreviousHash != Convert.ToHexStringLower(SHA256.HashData(previous.Body))
                || epoch < previous.Epoch || epoch > previous.Epoch + 1) throw ApiException.Conflict("Project key history changed.");
            var added = members.Except(oldMembers).ToArray();
            var removed = oldMembers.Except(members).ToArray();
            if (userId != project.OwnerUserId && (added.Length != 0 || removed.Any(x => x != userId))) throw ApiException.Forbidden();
            if (removed.Length != 0 && epoch != previous.Epoch + 1) throw ApiException.Invalid("Leaving members requires new project keys.");
        }
        if (state.Recipients.Any(x => !members.Contains(x.UserId))) throw ApiException.Invalid("Invalid project recipients.");
        if (project.Speech && (!state.NoRecovery || DeviceService.IsRecoveryId(state.DeviceId)
            || state.Recipients.Any(x => DeviceService.IsRecoveryId(x.DeviceId))))
            throw ApiException.Invalid("Speech settings cannot include a recovery key.");
        db.ProjectKeyStates.Add(new ProjectKeyState { ProjectId = project.Id, Version = version, Epoch = epoch, Body = keys.Body, Signature = keys.Signature });
        project.KeyVersion = version;
        await db.SaveChangesAsync(ct);
    }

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
        return new { sequence = project.ContentSequence, keyVersion = project.KeyVersion, hasMore = more,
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
        if (changed > 0) connections.Notify([userId], "projects", id);
    }

    private static object ItemDto(ProjectItem item) => new
    { item.Id, item.Kind, item.Version, item.Sequence, item.Position, item.KeyVersion, item.UserId, item.DeviceId, item.CreatedAt,
        body = Convert.ToBase64String(item.Body), signature = Convert.ToBase64String(item.Signature) };

    public async Task<object> PutContentAsync(Guid id, Guid itemId, Guid userId, ContentWrite request, CancellationToken ct, ApprovedDevice? signer = null)
    {
        var device = signer is not null && signer.UserId == userId && signer.Id == request.DeviceId
            ? signer
            : await devices.RequireDeviceAsync(userId, request.DeviceId, ct);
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
        var kind = content.Kind;
        if (ownerProject is { Dosi: true } && body.Length > MaximumItemBytes && kind != "message")
            throw ApiException.Invalid("Project content is too large.");
        var keyVersion = content.KeyVersion;
        var version = content.Version;
        if (kind is not ("message" or "task" or "repository") || content.ProjectId != id
            || content.Id != itemId || content.AuthorId != userId
            || content.DeviceId != device.Id || request.ExpectedVersion < 0 || version != request.ExpectedVersion + 1)
            throw ApiException.Invalid("Invalid project content identity.");
        if (Limits.Base64Length(content.Nonce, "Content nonce", 12) != 12
            || Limits.Base64Length(content.Ciphertext, "Encrypted content", limit) < 16)
            throw ApiException.Invalid("Invalid encrypted project content.");
        await using var transaction = await db.Database.BeginTransactionAsync(ct);
        var project = await RequireMemberForUpdateAsync(id, userId, ct);
        if (project.Notes && kind != "task") throw ApiException.Invalid("Messages and repositories do not go into your notes.");
        if (project.Speech && (kind != "task" || itemId != id || body.Length > MaximumSpeechBytes || DeviceService.IsRecoveryId(device.Id)))
            throw ApiException.Invalid("Invalid speech settings.");
        var existing = await db.ProjectItems.SingleOrDefaultAsync(x => x.ProjectId == id && x.Id == itemId, ct);
        if (existing is not null && existing.Body.AsSpan().SequenceEqual(body) && existing.Signature.AsSpan().SequenceEqual(signature)) return ItemDto(existing);
        if (project.KeyVersion == 0 || keyVersion != project.KeyVersion) throw ApiException.Conflict("Project keys changed; refresh before posting.");
        var epoch = await db.ProjectKeyStates.Where(x => x.ProjectId == id && x.Version == keyVersion).Select(x => x.Epoch).SingleAsync(ct);
        if (content.Epoch != epoch) throw ApiException.Invalid("The content belongs to another project key epoch.");
        if ((existing?.Version ?? 0) != request.ExpectedVersion || (existing is not null && existing.Kind != kind))
            throw ApiException.Conflict("This project item changed; refresh before retrying.");
        if (existing is { Kind: "message" } && existing.UserId != userId)
            throw ApiException.Forbidden("You can delete only your own messages.");
        if (existing is null && kind != "message" && await db.ProjectItems.CountAsync(x => x.ProjectId == id && x.Kind == kind, ct) >= 4096)
            throw ApiException.Conflict("The project has reached its item limit.");
        var incoming = (long)body.Length + signature.Length;
        var planned = (await plans.LimitsAsync(db, project.OwnerUserId, ct)).ProjectBytes;
        long? own = project.Dosi ? DosiProjectBytes : project.Notes ? NotesProjectBytes : null;
        var limitBytes = own is { } space ? Math.Min(planned ?? space, space) : planned;
        if (limitBytes is { } maximum && incoming > maximum)
            throw ApiException.OverLimit("project-data", maximum, "This item is larger than the project's storage limit.");
        var total = project.ContentBytes + incoming - (existing is null ? 0 : (long)existing.Body.Length + existing.Signature.Length);
        if (limitBytes is { } most && total > most)
            total -= await TrimHistoryAsync(project, itemId, total - most, most, ct);
        project.ContentBytes = total;
        project.ContentSequence = checked(project.ContentSequence + 1);
        var item = existing ?? new ProjectItem { ProjectId = id, Id = itemId, Position = project.ContentSequence, CreatedAt = clock.GetUtcNow() };
        item.Kind = kind; item.Version = version; item.KeyVersion = keyVersion;
        item.Sequence = project.ContentSequence; item.Body = body; item.Signature = signature;
        item.UserId = userId; item.DeviceId = device.Id;
        if (existing is null) db.ProjectItems.Add(item);
        await db.SaveChangesAsync(ct); await transaction.CommitAsync(ct);
        connections.Notify(await MemberIdsAsync(id, ct), "projectContent", id, item.Sequence);
        return ItemDto(item);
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

    private static T ReadBody<T>(byte[] body) where T : class => JsonSerializer.Deserialize<T>(body, StrictJson.Options) ?? throw ApiException.Invalid("Invalid project data.");
    private sealed record PreparedKeys(byte[] Body, byte[] Signature, KeyStateBody State);
    private sealed record SealedBody(string Nonce, string Ciphertext);
    private sealed record RecipientBody(Guid UserId, string DeviceId, string KemCiphertext, SealedBody Sealed);
    // Clients sign these JSON bodies and hash prior key states, so renaming "roomId" breaks both.
    private sealed record KeyStateBody([property: JsonPropertyName("roomId")] Guid ProjectId, Guid OwnerUserId, Guid AuthorId, string DeviceId,
        long Version, long Epoch, long CreatedAtMs, string PreviousHash, Dictionary<Guid, JsonElement> Members,
        RecipientBody[] Recipients, SealedBody? PreviousKey, bool NoRecovery = false);
    private sealed record ContentBody([property: JsonPropertyName("roomId")] Guid ProjectId, Guid Id, string Kind, long Version, long KeyVersion,
        long Epoch, Guid AuthorId, string DeviceId, string Nonce, string Ciphertext);

    public sealed record RecipientKeyWrite(string PublicKey, string Signature);
    public sealed record ProjectKeyWrite(string DeviceId, string Body, string Signature);
    public sealed record ContentWrite(long ExpectedVersion, string DeviceId, string Body, string Signature);
    public sealed record ConversationClear(long Position);
    public sealed record MembershipWrite(ProjectKeyWrite? Keys = null);
}
