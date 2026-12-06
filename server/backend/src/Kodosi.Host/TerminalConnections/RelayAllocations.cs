using System.Collections.Concurrent;
using System.Net;
using System.Security.Cryptography;

namespace Kodosi.TerminalConnections;

internal sealed record RelaySettings(string? Address, int Port)
{
    internal const int DefaultPort = 3478;

    public RelayPlace? Place => Address is null ? null : new RelayPlace(Address, Port);

    public static RelaySettings From(IConfiguration configuration)
    {
        var address = configuration["Relay:Address"];
        var port = configuration.GetValue("Relay:Port", DefaultPort);
        if (port is < 1 or > ushort.MaxValue) throw new InvalidOperationException("Relay:Port must be a UDP port.");
        if (string.IsNullOrWhiteSpace(address)) return new RelaySettings(null, port);
        if (Uri.CheckHostName(address) == UriHostNameType.Unknown) throw new InvalidOperationException("Relay:Address must be a host name or an IP address.");
        return new RelaySettings(address, port);
    }
}

internal sealed class Allocation
{
    internal const int SecretBytes = 32;
    private const double BytesEachSecond = 10_000_000;
    private const double BurstBytes = 2_000_000;
    private const double BindsEachSecond = 2;
    private const double BurstBinds = 10;
    private readonly Lock sync = new();
    private readonly SocketAddress?[] addresses = new SocketAddress?[2];
    private readonly long[] boundAt = new long[2];
    private TokenBucket bandwidth;
    private TokenBucket binds;

    public Allocation(ulong id, TimeProvider clock)
    {
        Id = id;
        Secrets = [RandomNumberGenerator.GetBytes(SecretBytes), RandomNumberGenerator.GetBytes(SecretBytes)];
        bandwidth = new TokenBucket(BurstBytes, BytesEachSecond, clock);
        binds = new TokenBucket(BurstBinds, BindsEachSecond, clock);
    }

    public bool MayBind()
    {
        lock (sync) return binds.TryTake(1);
    }

    public ulong Id { get; }

    public byte[][] Secrets { get; }

    public bool Bind(int slot, long time, SocketAddress from)
    {
        lock (sync)
        {
            if (time <= boundAt[slot]) return false;
            boundAt[slot] = time;
            var copy = new SocketAddress(from.Family, from.Size);
            from.Buffer.Span[..from.Size].CopyTo(copy.Buffer.Span);
            addresses[slot] = copy;
            return true;
        }
    }

    public SocketAddress? Peer(SocketAddress from, int bytes)
    {
        lock (sync)
        {
            var to = from.Equals(addresses[0]) ? addresses[1] : from.Equals(addresses[1]) ? addresses[0] : null;
            return to is not null && bandwidth.TryTake(bytes) ? to : null;
        }
    }
}

internal sealed class SourceLimit
{
    private const int Shards = 4096;
    private readonly Lock[] locks = [.. Enumerable.Range(0, Shards).Select(_ => new Lock())];
    private readonly TokenBucket[] buckets;

    public SourceLimit(double burst, double eachSecond, TimeProvider clock) =>
        buckets = [.. Enumerable.Range(0, Shards).Select(_ => new TokenBucket(burst, eachSecond, clock))];

    public bool TryTake(SocketAddress from)
    {
        var hash = new HashCode();
        hash.AddBytes(from.Buffer.Span[4..from.Size]);
        var shard = (int)((uint)hash.ToHashCode() % Shards);
        lock (locks[shard]) return buckets[shard].TryTake(1);
    }
}

internal sealed class RelayAllocations(TimeProvider clock)
{
    internal const int IdBytes = 7;
    private const ulong Ids = 1UL << (8 * IdBytes);
    private readonly ConcurrentDictionary<ulong, Allocation> allocations = new();

    public int Count => allocations.Count;

    public Allocation Open()
    {
        while (true)
        {
            var id = BitConverter.ToUInt64(RandomNumberGenerator.GetBytes(sizeof(ulong))) % Ids;
            var allocation = new Allocation(id, clock);
            if (id != 0 && allocations.TryAdd(id, allocation)) return allocation;
        }
    }

    public Allocation? Find(ulong id) => allocations.GetValueOrDefault(id);

    public void Close(ulong id) => allocations.TryRemove(id, out _);

    public void Clear() => allocations.Clear();
}
