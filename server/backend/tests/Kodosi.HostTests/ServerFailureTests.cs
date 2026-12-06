using System.Text.Json;
using Kodosi.TerminalConnections;
using Microsoft.AspNetCore.Http;
using Microsoft.EntityFrameworkCore;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Logging.Abstractions;
using Npgsql;
using Xunit;

namespace Kodosi.HostTests;

public sealed class ServerFailureTests
{
    private static ServerMetrics Metrics()
    {
        var meters = new ServiceCollection().AddMetrics().BuildServiceProvider().GetRequiredService<System.Diagnostics.Metrics.IMeterFactory>();
        return new ServerMetrics(meters, new ConnectionDirectory(TimeProvider.System), new Kodosi.Security.DeviceSessions(TimeProvider.System));
    }

    private static async Task<(int Status, JsonElement? Body)> AnswerAsync(Exception error, ServerMetrics metrics, bool aborted = false)
    {
        using var request = new CancellationTokenSource();
        if (aborted) await request.CancelAsync();
        var context = new DefaultHttpContext { RequestAborted = request.Token };
        context.Response.Body = new MemoryStream();
        await new ApiErrors(_ => throw error, metrics, NullLogger<ApiErrors>.Instance).InvokeAsync(context);
        if (context.Response.Body.Length == 0) return (context.Response.StatusCode, null);
        context.Response.Body.Position = 0;
        using var json = await JsonDocument.ParseAsync(context.Response.Body, cancellationToken: TestContext.Current.CancellationToken);
        return (context.Response.StatusCode, json.RootElement.Clone());
    }

    [Fact]
    public async Task EachFailureGetsTheAnswerOfTheContractAndOnlyServerFaultsCount()
    {
        var metrics = Metrics();
        var (status, body) = await AnswerAsync(ApiException.Forbidden("Remove a device."), metrics);
        Assert.Equal(403, status);
        Assert.Equal("Remove a device.", body!.Value.GetProperty("error").GetString());

        Assert.Equal(400, (await AnswerAsync(new JsonException("bad"), metrics)).Status);
        Assert.Equal(409, (await AnswerAsync(new DbUpdateConcurrencyException("raced"), metrics)).Status);
        var unique = new DbUpdateException("duplicate", new PostgresException("duplicate", "ERROR", "ERROR", PostgresErrorCodes.UniqueViolation));
        Assert.Equal(409, (await AnswerAsync(unique, metrics)).Status);
        Assert.Equal(0, metrics.Read().Failed);

        var (unavailable, why) = await AnswerAsync(new DbUpdateException("down", new NpgsqlException("down", new TimeoutException())), metrics);
        Assert.Equal(503, unavailable);
        Assert.Equal("The Kodosi server could not reach its database. Try again in a moment.", why!.Value.GetProperty("error").GetString());
        var (fault, text) = await AnswerAsync(new InvalidOperationException("a private detail"), metrics);
        Assert.Equal(500, fault);
        Assert.DoesNotContain("private", text!.Value.GetProperty("error").GetString());
        Assert.Equal(2, metrics.Read().Failed);

        var (cancelled, nothing) = await AnswerAsync(new OperationCanceledException(), metrics, aborted: true);
        Assert.Equal(200, cancelled);
        Assert.Null(nothing);
    }
}
