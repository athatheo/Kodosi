using System.Net.Http.Headers;
using System.Net.Http.Json;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text.Json;
using Kodosi.TerminalConnections;
using Kodosi.Security;
using Microsoft.AspNetCore.Authentication.JwtBearer;
using Microsoft.AspNetCore.Hosting;
using Microsoft.AspNetCore.Mvc.Testing;
using Microsoft.AspNetCore.TestHost;
using Microsoft.Extensions.Configuration;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.DependencyInjection.Extensions;
using Microsoft.Extensions.Hosting;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Protocols.OpenIdConnect;
using Microsoft.IdentityModel.Tokens;
using Xunit;

namespace Kodosi.HostTests;

internal sealed class BackendApplication(string connection, Action<IServiceCollection>? configure = null, IReadOnlyDictionary<string, string?>? settings = null)
    : WebApplicationFactory<Program>
{
    public const string Issuer = "https://auth.kodosi.com/realms/kodosi";
    private static readonly RSAParameters KeyParameters = CreateKeyParameters();
    private readonly string keyId = Guid.NewGuid().ToString("N");

    private static RSAParameters CreateKeyParameters()
    {
        using var rsa = RSA.Create(2048);
        return rsa.ExportParameters(includePrivateParameters: true);
    }

    private RsaSecurityKey SigningKey() => new(KeyParameters) { KeyId = keyId };

    public static BackendApplication WithClock(string connection, TimeProvider clock) =>
        new(connection, services =>
        {
            services.RemoveAll<TimeProvider>(); services.AddSingleton(clock);
        });

    protected override void ConfigureWebApplicationBuilder(IHostApplicationBuilder builder) =>
        builder.Configuration.AddInMemoryCollection(new Dictionary<string, string?>
        {
            ["ConnectionStrings:Kodosi"] = connection,
            ["Logging:LogLevel:Default"] = "Warning",
        }.Concat(settings ?? new Dictionary<string, string?>()));

    protected override void ConfigureWebHost(IWebHostBuilder builder)
    {
        builder.ConfigureTestServices(services => services.PostConfigure<JwtBearerOptions>(JwtBearerDefaults.AuthenticationScheme, options =>
        {
            var config = new OpenIdConnectConfiguration { Issuer = Issuer };
            config.SigningKeys.Add(SigningKey());
            options.ConfigurationManager = new Microsoft.IdentityModel.Protocols.StaticConfigurationManager<OpenIdConnectConfiguration>(config);
        }));
        if (configure is not null) builder.ConfigureTestServices(configure);
    }

    public string Token(string subject, string audience = "kodosi-app", DateTimeOffset? authenticatedAt = null, DateTimeOffset? expires = null)
    {
        Dictionary<string, object> claims = new() { ["sub"] = subject, ["preferred_username"] = subject };
        if (authenticatedAt is { } at) claims["auth_time"] = at.ToUnixTimeSeconds();
        return new JsonWebTokenHandler().CreateToken(new SecurityTokenDescriptor
        {
            Issuer = Issuer,
            Audience = audience,
            Claims = claims,
            NotBefore = DateTime.UtcNow.AddMinutes(-1),
            Expires = expires?.UtcDateTime ?? DateTime.UtcNow.AddMinutes(10),
            SigningCredentials = new SigningCredentials(SigningKey(), SecurityAlgorithms.RsaSha256),
        });
    }

    public async Task<ApiDevice> EnrollAsync(string subject)
    {
        var client = CreateClient(); var token = Token(subject);
        client.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", token);
        var me = await client.GetFromJsonAsync<JsonElement>("/api/me", TestContext.Current.CancellationToken);
        var user = me.GetProperty("id").GetGuid();
        var device = new DeviceFixture(user, $"{subject}-device");
        using var enrolled = await EnrollFirstAsync(client, device);
        await SuccessAsync(enrolled);
        return new ApiDevice(client, token, device, await OpenDeviceSessionAsync(client, device));
    }

    public static async Task<HttpResponseMessage> EnrollFirstAsync(HttpClient client, DeviceFixture device)
    {
        var challenge = await ChallengeAsync(client, "/api/me/devices/challenge");
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var cert = device.CertificateBody(device.DeviceId, now);
        var list = DeviceFixture.ListBody(device.UserId, 1, [(device.DeviceId, device.DeviceId)], device.DeviceId, now);
        return await client.PostAsJsonAsync("/api/me/devices", new
        {
            deviceId = device.DeviceId,
            signingPublicKey = Convert.ToBase64String(device.SigningKey),
            challengeId = challenge.Id,
            popSignature = Convert.ToBase64String(device.Sign(Proofs.Tagged(DomainTags.DevicePopV1, challenge.Bytes))),
            deviceCertificate = Convert.ToBase64String(cert),
            deviceCertificateSignature = device.SignedCertificate(cert),
            signedDeviceList = Convert.ToBase64String(list),
            signedDeviceListSignature = device.SignedList(list),
        }, TestContext.Current.CancellationToken);
    }

    public static async Task<string> OpenDeviceSessionAsync(HttpClient client, DeviceFixture device)
    {
        var challenge = await ChallengeAsync(client, "/api/me/devices/challenge");
        using var opened = await client.PostAsJsonAsync("/api/me/device-sessions", new
        {
            deviceId = device.DeviceId,
            challengeId = challenge.Id,
            signature = Convert.ToBase64String(device.Sign(Proofs.DeviceSession(device.UserId, device.DeviceId, challenge.Id, challenge.Bytes))),
        }, TestContext.Current.CancellationToken);
        await SuccessAsync(opened);
        return (await opened.Content.ReadFromJsonAsync<JsonElement>(TestContext.Current.CancellationToken)).GetProperty("session").GetString()!;
    }

    private static async Task<(Guid Id, byte[] Bytes)> ChallengeAsync(HttpClient client, string path)
    {
        using var response = await client.PostAsync(path, null, TestContext.Current.CancellationToken); await SuccessAsync(response);
        var json = await response.Content.ReadFromJsonAsync<JsonElement>(TestContext.Current.CancellationToken);
        return (json.GetProperty("challengeId").GetGuid(), Convert.FromBase64String(json.GetProperty("challengeBytes").GetString()!));
    }

    public static Task<HttpRequestMessage> SignedAsync(ApiDevice actor, HttpMethod method, string path, object? body = null)
    {
        var request = new HttpRequestMessage(method, path);
        if (body is not null)
        {
            request.Content = new ByteArrayContent(JsonSerializer.SerializeToUtf8Bytes(body, TestJson.Options));
            request.Content.Headers.ContentType = new MediaTypeHeaderValue("application/json");
        }
        request.Headers.Add("X-Kodosi-Device-Id", actor.Fixture.DeviceId);
        request.Headers.Add("X-Kodosi-Device-Session", actor.Session);
        return Task.FromResult(request);
    }

    public static async Task<JsonElement> CallAsync(ApiDevice actor, HttpMethod method, string path, object? body = null)
    {
        using var request = await SignedAsync(actor, method, path, body);
        using var response = await actor.Client.SendAsync(request, TestContext.Current.CancellationToken); await SuccessAsync(response);
        return response.Content.Headers.ContentLength == 0 || response.StatusCode == System.Net.HttpStatusCode.NoContent
            ? default : await response.Content.ReadFromJsonAsync<JsonElement>(TestContext.Current.CancellationToken);
    }

    public async Task<WebSocket> ConnectAsync(ApiDevice actor)
    {
        var client = Server.CreateWebSocketClient(); client.ConfigureRequest = request => request.Headers.Authorization = "Bearer " + actor.Token;
        var socket = await client.ConnectAsync(new Uri("ws://localhost/ws/device"), TestContext.Current.CancellationToken);
        await SendAsync(socket, new { type = "hello", protocolVersion = ContractVersions.TerminalConnection, deviceId = actor.Fixture.DeviceId, deviceSession = actor.Session, hosts = false });
        Assert.Equal("ready", (await JsonAsync(socket)).GetProperty("type").GetString());
        Assert.Equal("hosts", (await JsonAsync(socket)).GetProperty("type").GetString());
        Assert.Equal("presence", (await JsonAsync(socket)).GetProperty("type").GetString());
        return socket;
    }

    public static byte[] PipeFrame(Guid pipe, byte[] payload) => [.. pipe.ToByteArray(bigEndian: true), .. payload];

    public static async Task SuccessAsync(HttpResponseMessage response) => Assert.True(response.IsSuccessStatusCode,
        $"{response.StatusCode}: {await response.Content.ReadAsStringAsync(TestContext.Current.CancellationToken)}");
    public static Task SendAsync(WebSocket socket, object body) => socket.SendAsync(new ArraySegment<byte>(JsonSerializer.SerializeToUtf8Bytes(body, TestJson.Options)), WebSocketMessageType.Text, true, TestContext.Current.CancellationToken);
    public static async Task<(WebSocketMessageType Type, byte[] Bytes)> FrameAsync(WebSocket socket)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken); deadline.CancelAfter(TimeSpan.FromSeconds(10));
        using var reader = new MessageReader(socket);
        var type = await reader.ReadAsync(512 * 1024, deadline.Token) ?? throw new InvalidOperationException("Socket closed before expected frame.");
        return (type, reader.Message.ToArray());
    }
    public static async Task<JsonElement> JsonAsync(WebSocket socket)
    {
        var frame = await FrameAsync(socket); Assert.Equal(WebSocketMessageType.Text, frame.Type);
        return JsonElement.Parse(frame.Bytes);
    }
    public static async Task EndsAsync(WebSocket socket)
    {
        var error = await Assert.ThrowsAnyAsync<Exception>(() => FrameAsync(socket));
        Assert.True(error is InvalidOperationException or WebSocketException or IOException, $"The socket did not end: {error.GetType().Name}");
    }
}

internal static class TestJson
{
    public static readonly JsonSerializerOptions Options = new(JsonSerializerDefaults.Web);
}

internal sealed record ApiDevice(HttpClient Client, string Token, DeviceFixture Fixture, string Session) : IDisposable
{
    public void Dispose() => Client.Dispose();
}
