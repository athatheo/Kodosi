using System.Buffers;
using System.Collections.Concurrent;
using System.Net.WebSockets;
using System.Threading.Channels;

namespace Kodosi.TerminalConnections;

internal sealed class DeviceConnection : IAsyncDisposable
{
    internal const long RelayQueueBytes = 16 * 1024 * 1024;
    internal const long BacklogBytes = RelayQueueBytes * 3 / 4;
    internal const int FrameOverhead = 80;
    private const long QueueBytes = 2 * RelayQueueBytes;
    private const WebSocketCloseStatus ServiceRestart = (WebSocketCloseStatus)1012;
    private static readonly TimeSpan CloseWait = TimeSpan.FromSeconds(2);
    // The largest finite delay supported by a .NET timer.
    private const long MaxDelayMs = uint.MaxValue - 1;
    private readonly Channel<Outgoing> queue = Channel.CreateUnbounded<Outgoing>(new UnboundedChannelOptions { SingleReader = true });
    private readonly CancellationTokenSource stopped = new();
    private readonly CancellationTokenSource expired = new();
    private readonly ITimer expiryTimer;
    private readonly Lock expirySync = new();
    private readonly Lock stopSync = new();
    private readonly RelayBudget relays;
    private readonly TimeProvider clock;
    private readonly Task writer;
    private DateTimeOffset expires;
    private long queued;
    private long heard;
    private long sendingSince;
    private long backlogSince;
    private int closing;
    private int stopping;
    private bool expiryEnded;
    private bool stopDisposed;

    public DeviceConnection(WebSocket socket, Guid userId, string deviceId, RelayBudget relays, TimeProvider clock, bool hosts = false)
    {
        Socket = socket; UserId = userId; DeviceId = deviceId; Hosts = hosts;
        this.relays = relays;
        this.clock = clock;
        expiryTimer = clock.CreateTimer(static state => ((DeviceConnection)state!).CheckExpiry(), this,
            Timeout.InfiniteTimeSpan, Timeout.InfiniteTimeSpan);
        heard = clock.GetTimestamp();
        writer = WriteAsync();
    }

    public WebSocket Socket { get; }
    public Guid UserId { get; }
    public string DeviceId { get; }
    public bool Hosts { get; }
    public CancellationToken Stopped => stopped.Token;
    public CancellationToken Expired => expired.Token;
    public bool IsOpen => Volatile.Read(ref closing) == 0 && Volatile.Read(ref stopping) == 0 && Socket.State == WebSocketState.Open;

    public TimeSpan Silence => clock.GetElapsedTime(Volatile.Read(ref heard));

    public TimeSpan Sending => Volatile.Read(ref sendingSince) is var since and not 0 ? clock.GetElapsedTime(since) : TimeSpan.Zero;

    public TimeSpan Backlog => Volatile.Read(ref backlogSince) is var since and not 0 ? clock.GetElapsedTime(since) : TimeSpan.Zero;

    public void Heard() => Volatile.Write(ref heard, clock.GetTimestamp());

    public void ExtendUntil(DateTimeOffset value)
    {
        lock (expirySync)
        {
            if (expiryEnded || Volatile.Read(ref stopping) != 0 || value <= expires) return;
            expires = value;
            ScheduleExpiry(value - clock.GetUtcNow());
        }
    }

    private void ScheduleExpiry(TimeSpan remaining)
    {
        var delay = Math.Clamp((long)Math.Ceiling(remaining.TotalMilliseconds), 0, MaxDelayMs);
        expiryTimer.Change(TimeSpan.FromMilliseconds(delay), Timeout.InfiniteTimeSpan);
    }

    private void CheckExpiry()
    {
        lock (expirySync)
        {
            if (expiryEnded || Volatile.Read(ref stopping) != 0) return;
            // A renewal can arrive while the previous timer callback is queued.
            var remaining = expires - clock.GetUtcNow();
            if (remaining > TimeSpan.Zero)
            {
                ScheduleExpiry(remaining);
                return;
            }
            expiryEnded = true;
        }
        // A cancellation callback can remove the socket from the directory
        // that holds its own lock while renewing us.
        expired.Cancel();
    }

    public bool Send(byte[] message)
    {
        if (!IsOpen) return false;
        var cost = Cost(message.Length);
        if (Interlocked.Add(ref queued, cost) <= QueueBytes && queue.Writer.TryWrite(new Outgoing(message, WebSocketMessageType.Text))) return true;
        Interlocked.Add(ref queued, -cost);
        Abort();
        return false;
    }

    public Relayed Relay(ReadOnlySpan<byte> frame)
    {
        if (!IsOpen) return Relayed.Slow;
        // Only full transport blocks have predictable reuse. Rounding a short
        // final block up to the next pool bucket can halve the queue capacity.
        var rented = frame.Length == MessageReader.RelayBlockBytes
            ? ArrayPool<byte>.Shared.Rent(frame.Length) : null;
        var admission = Reserve(Cost(rented?.Length ?? frame.Length));
        if (admission != Relayed.Sent)
        {
            if (rented is not null) ArrayPool<byte>.Shared.Return(rented);
            return admission;
        }

        if (rented is not null) frame.CopyTo(rented);
        var outgoing = new Outgoing(rented ?? frame.ToArray(), WebSocketMessageType.Binary, rented is not null);
        if (queue.Writer.TryWrite(outgoing)) return Relayed.Sent;
        Release(outgoing);
        return Relayed.Slow;
    }

    private Relayed Reserve(long cost)
    {
        var taken = Interlocked.Add(ref queued, cost) <= RelayQueueBytes ? relays.TryTake(UserId, cost) : Relayed.Slow;
        if (taken != Relayed.Sent) Interlocked.Add(ref queued, -cost);
        return taken;
    }

    public void Close()
    {
        if (Interlocked.Exchange(ref closing, 1) == 0) queue.Writer.TryComplete();
    }

    public void Abort()
    {
        lock (stopSync)
        {
            if (stopDisposed || Interlocked.Exchange(ref stopping, 1) != 0) return;
            queue.Writer.TryComplete();
            stopped.Cancel();
            Socket.Abort();
        }
    }

    private static long Cost(int length) => (long)length + FrameOverhead;

    private void Release(Outgoing item)
    {
        var cost = Cost(item.Bytes.Length);
        Interlocked.Add(ref queued, -cost);
        if (item.Type == WebSocketMessageType.Binary) relays.Give(UserId, cost);
        if (item.Pooled) ArrayPool<byte>.Shared.Return(item.Bytes);
    }

    private void NoteBacklog()
    {
        if (Interlocked.Read(ref queued) <= BacklogBytes) Volatile.Write(ref backlogSince, 0);
        else if (Volatile.Read(ref backlogSince) == 0) Volatile.Write(ref backlogSince, clock.GetTimestamp());
    }

    private async Task WriteAsync()
    {
        try
        {
            while (await queue.Reader.WaitToReadAsync(Stopped))
                while (queue.Reader.TryRead(out var item))
                {
                    try
                    {
                        if (Volatile.Read(ref closing) != 0) continue;
                        Volatile.Write(ref sendingSince, clock.GetTimestamp());
                        await Socket.SendAsync(item.Message, item.Type, true, Stopped);
                    }
                    finally
                    {
                        Volatile.Write(ref sendingSince, 0);
                        Release(item);
                        NoteBacklog();
                    }
                }
            if (Volatile.Read(ref closing) != 0)
            {
                using var deadline = new CancellationTokenSource(CloseWait, clock);
                using var ending = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token, Stopped);
                await Socket.CloseOutputAsync(ServiceRestart, "The Kodosi server is restarting.", ending.Token);
            }
        }
        catch (Exception error) when (error is OperationCanceledException or WebSocketException or IOException or ObjectDisposedException)
        {
        }
        finally
        {
            Abort();
            while (queue.Reader.TryRead(out var left)) Release(left);
        }
    }

    public async ValueTask DisposeAsync()
    {
        Abort();
        await writer;
        lock (expirySync) expiryEnded = true;
        await expiryTimer.DisposeAsync();
        expired.Dispose();
        lock (stopSync)
        {
            stopDisposed = true;
            stopped.Dispose();
            Socket.Dispose();
        }
    }

    private readonly record struct Outgoing(byte[] Bytes, WebSocketMessageType Type, bool Pooled = false)
    {
        public ReadOnlyMemory<byte> Message => Pooled ? Bytes.AsMemory(0, MessageReader.RelayBlockBytes) : Bytes;
    }
}

internal sealed record Pipe(Guid Id, Guid SessionId, DeviceConnection Viewer, DeviceConnection Host)
{
    public bool IsCall => SessionId == Guid.Empty;
}

internal enum Relayed { Sent, Slow, Busy }

internal sealed class RelayBudget(long limit, long accountLimit = RelayBudget.AccountBytes)
{
    public const long ServerBytes = 256L * 1024 * 1024;
    public const long AccountBytes = 32L * 1024 * 1024;
    private readonly ConcurrentDictionary<Guid, long> accounts = new();
    private long used;

    public long Used => Interlocked.Read(ref used);

    public Relayed TryTake(Guid account, long bytes)
    {
        if (accounts.AddOrUpdate(account, static (_, taken) => taken, static (_, held, taken) => held + taken, bytes) > accountLimit)
        {
            GiveBack(account, bytes);
            return Relayed.Slow;
        }
        if (Interlocked.Add(ref used, bytes) <= limit) return Relayed.Sent;
        Interlocked.Add(ref used, -bytes);
        GiveBack(account, bytes);
        return Relayed.Busy;
    }

    public void Give(Guid account, long bytes)
    {
        Interlocked.Add(ref used, -bytes);
        GiveBack(account, bytes);
    }

    private void GiveBack(Guid account, long bytes)
    {
        if (accounts.AddOrUpdate(account, static (_, given) => -given, static (_, held, given) => held - given, bytes) == 0)
            accounts.TryRemove(KeyValuePair.Create(account, 0L));
    }
}
