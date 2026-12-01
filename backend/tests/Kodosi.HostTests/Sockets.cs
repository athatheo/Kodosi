using System.Net.WebSockets;
using System.Text.Json;
using System.Threading.Channels;
using Xunit;

namespace Kodosi.HostTests;

internal class FakeSocket(bool blockWrites = false) : WebSocket
{
    private WebSocketState state = WebSocketState.Open;
    public override WebSocketCloseStatus? CloseStatus => null;
    public override string? CloseStatusDescription => null;
    public override WebSocketState State => state;
    public override string? SubProtocol => null;
    public override void Abort() => state = WebSocketState.Aborted;
    public override Task CloseAsync(WebSocketCloseStatus closeStatus, string? statusDescription, CancellationToken cancellationToken) { state = WebSocketState.Closed; return Task.CompletedTask; }
    public override Task CloseOutputAsync(WebSocketCloseStatus closeStatus, string? statusDescription, CancellationToken cancellationToken) => CloseAsync(closeStatus, statusDescription, cancellationToken);
    public override void Dispose() => state = WebSocketState.Closed;
    public override Task<WebSocketReceiveResult> ReceiveAsync(ArraySegment<byte> buffer, CancellationToken cancellationToken) => throw new NotSupportedException();
    public override Task SendAsync(ArraySegment<byte> buffer, WebSocketMessageType messageType, bool endOfMessage, CancellationToken cancellationToken)
        => blockWrites ? Task.Delay(Timeout.Infinite, cancellationToken) : Task.CompletedTask;
}

internal sealed class CapturingSocket : FakeSocket
{
    private readonly Channel<(WebSocketMessageType Type, byte[] Bytes)> frames = Channel.CreateUnbounded<(WebSocketMessageType, byte[])>();

    public bool Quiet => !frames.Reader.TryPeek(out _);

    public override Task SendAsync(ArraySegment<byte> buffer, WebSocketMessageType type, bool endOfMessage, CancellationToken ct)
    {
        frames.Writer.TryWrite((type, buffer.ToArray()));
        return Task.CompletedTask;
    }

    public async Task<JsonElement> NextAsync()
    {
        while (true)
            if (await FrameAsync() is (WebSocketMessageType.Text, var bytes)) return JsonElement.Parse(bytes);
    }

    public async Task<JsonElement> NextAsync(string type)
    {
        while (true)
            if (await NextAsync() is var message && message.GetProperty("type").GetString() == type) return message;
    }

    public async Task<string?> NextSurfaceAsync() => (await NextAsync()).GetProperty("surface").GetString();

    public async Task<JsonElement> ChangedAsync(string surface)
    {
        while (true)
            if (await NextAsync("changed") is var notice && notice.GetProperty("surface").GetString() == surface) return notice;
    }

    public async Task<byte[]> BinaryAsync()
    {
        while (true)
            if (await FrameAsync() is (WebSocketMessageType.Binary, var bytes)) return bytes;
    }

    private Task<(WebSocketMessageType Type, byte[] Bytes)> FrameAsync()
    {
        var ct = TestContext.Current.CancellationToken;
        return frames.Reader.ReadAsync(ct).AsTask().WaitAsync(TimeSpan.FromSeconds(5), ct);
    }
}
