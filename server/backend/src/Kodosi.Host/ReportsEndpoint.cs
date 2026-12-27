using System.Text;
using Kodosi.Accounts;
using Kodosi.Data;
using Kodosi.Projects;
using Microsoft.EntityFrameworkCore;

namespace Kodosi;

internal static partial class ReportsEndpoint
{
    private const int Capacity = 10_000;
    private const int PerReporter = 100;

    public static void MapReports(this IEndpointRouteBuilder app) =>
        app.MapPost("/api/reports", ReceiveAsync).RequireAuthorization().RequireRateLimiting(RateLimits.Report);

    private sealed record Submission(Guid ReportId, Target Target, string? Note = null);
    private sealed record Target(string Kind, string? Username = null, Guid? ProjectId = null, Guid? ItemId = null);

    private static async Task<IResult> ReceiveAsync(Submission body, DeviceCaller caller, KodosiDbContext db,
        ProjectService projects, TimeProvider clock, ILoggerFactory loggers, CancellationToken ct)
    {
        var note = Limits.Visible(body.Note).Trim();
        if (Encoding.UTF8.GetByteCount(note) > ContentReport.MaximumNoteBytes)
            throw ApiException.Invalid($"A note has at most {ContentReport.MaximumNoteBytes} UTF-8 bytes.");
        var report = new ContentReport
        {
            ReporterId = caller.User.Id, Id = Limits.Id(body.ReportId, "Report ID"), CreatedAt = clock.GetUtcNow(), Note = note
        };
        // AccountGate serializes retries from all of this person's devices.
        if (await db.Reports.AnyAsync(x => x.ReporterId == report.ReporterId && x.Id == report.Id, ct))
            return Results.NoContent();

        await using var tx = await db.Database.BeginTransactionAsync(ct);
        switch (body.Target)
        {
            case { Kind: "person", ProjectId: null, ItemId: null }:
                // Reporting a name must not reveal whether the account exists.
                report.Username = Limits.Text(body.Target.Username, "Username", 64).ToLowerInvariant();
                break;
            case { Kind: "projectMessage", Username: null, ProjectId: { } project, ItemId: { } item }:
                var room = await projects.RequireMemberForUpdateAsync(project, report.ReporterId, ct);
                if (room.Dosi || room.Speech || room.Notes) throw ApiException.Missing();
                report.AuthorId = await db.ProjectItems
                    .Where(x => x.ProjectId == project && x.Id == item && x.Kind == "message" && x.UserId != report.ReporterId)
                    .Select(x => (Guid?)x.UserId).SingleOrDefaultAsync(ct) ?? throw ApiException.Missing();
                report.ProjectId = project;
                report.ItemId = item;
                break;
            case { Kind: "agentReply" or "dosiReply" or "image" or "sketch", Username: null, ProjectId: null, ItemId: null } when note.Length > 0:
                break;
            default:
                throw ApiException.Invalid("Invalid report target or missing description.");
        }
        report.Kind = body.Target.Kind;
        // Bound the inbox across accounts without silently dropping an earlier report.
        await db.Database.ExecuteSqlRawAsync("LOCK TABLE content_reports IN SHARE ROW EXCLUSIVE MODE", ct);
        if (await db.Reports.CountAsync(ct) >= Capacity)
            throw new ApiException(StatusCodes.Status503ServiceUnavailable, "The report inbox is full. Try again later.");
        if (await db.Reports.CountAsync(x => x.ReporterId == report.ReporterId, ct) >= PerReporter)
            throw new ApiException(StatusCodes.Status429TooManyRequests, "You have too many reports waiting for review. Try again later.");
        db.Reports.Add(report);
        await db.SaveChangesAsync(ct);
        await tx.CommitAsync(ct);
        Received(loggers.CreateLogger("Kodosi.Reports"));
        return Results.NoContent();
    }

    [LoggerMessage(Level = LogLevel.Warning, Message = "A report is ready for review.")]
    private static partial void Received(ILogger logger);
}
