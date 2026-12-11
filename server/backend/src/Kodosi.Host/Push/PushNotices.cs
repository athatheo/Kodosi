using System.Threading.Channels;

namespace Kodosi.Push;

internal sealed partial class PushNotices(SessionAlerts alerts, PushDelivery delivery, PushRecords records, PushSettings settings,
    TimeProvider clock, ILogger<PushNotices> logger) : BackgroundService
{
    private const int MostQueued = 1024;
    private const int MostSending = 8;
    private static readonly TimeSpan Tick = TimeSpan.FromSeconds(1);
    private static readonly TimeSpan SaveRetry = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan LastSave = TimeSpan.FromSeconds(5);
    private readonly Channel<PushWork>[] lanes = [.. Enumerable.Range(0, MostSending).Select(_ => Channel.CreateBounded<PushWork>(
        new BoundedChannelOptions(MostQueued / MostSending) { SingleReader = true, SingleWriter = true }))];

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        if (!settings.Sends) return;
        alerts.Follow();
        try
        {
            alerts.Restore(await records.LoadAsync(stoppingToken));
            await Task.WhenAll([QueueAsync(stoppingToken), KeepAsync(stoppingToken), .. lanes.Select(lane => SendAsync(lane, stoppingToken))]);
        }
        catch (OperationCanceledException) when (stoppingToken.IsCancellationRequested)
        {
        }
        finally
        {
            alerts.Unfollow();
            using var stopping = new CancellationTokenSource(LastSave, clock);
            try
            {
                await SaveAsync(stopping.Token);
            }
            catch (OperationCanceledException) when (stopping.IsCancellationRequested)
            {
            }
        }
    }

    private async Task KeepAsync(CancellationToken ct)
    {
        using var timer = new PeriodicTimer(Tick, clock);
        while (await timer.WaitForNextTickAsync(ct))
            if (!await SaveAsync(ct)) await Task.Delay(SaveRetry, clock, ct);
    }

    private async Task<bool> SaveAsync(CancellationToken ct)
    {
        var unsaved = alerts.TakeUnsaved();
        if (unsaved.Count == 0) return true;
        var saved = false;
        try
        {
            saved = await records.SaveAsync(unsaved, ct);
        }
        finally
        {
            if (!saved) alerts.SaveLater(unsaved);
        }
        return saved;
    }

    private async Task QueueAsync(CancellationToken ct)
    {
        using var timer = new PeriodicTimer(Tick, clock);
        while (await timer.WaitForNextTickAsync(ct))
        {
            alerts.QueueDue(Queue);
            delivery.QueueWithdrawals(Queue);
        }
    }

    private bool Queue(PushWork work) => lanes[(uint)work.OwnerId.GetHashCode() % MostSending].Writer.TryWrite(work);

    private async Task SendAsync(Channel<PushWork> lane, CancellationToken ct)
    {
        await foreach (var work in lane.Reader.ReadAllAsync(ct))
            try
            {
                await delivery.DeliverAsync(work, ct);
            }
            catch (Exception error) when (!ct.IsCancellationRequested)
            {
                if (Failures.IsDatabaseUnavailable(error)) Unreachable(logger, Failures.Describe(error));
                else Failed(logger, error);
            }
            finally
            {
                alerts.Finish(work);
            }
    }

    [LoggerMessage(Level = LogLevel.Warning, Message = "The database was not reachable during push delivery: {Failure}")]
    private static partial void Unreachable(ILogger logger, string failure);

    [LoggerMessage(Level = LogLevel.Error, Message = "A push notification failed")]
    private static partial void Failed(ILogger logger, Exception error);
}
