using System.Net;
using Kodosi.Data;
using Kodosi.Push;
using Kodosi.Security;
using Kodosi.TerminalConnections;
using Microsoft.EntityFrameworkCore;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Logging.Abstractions;
using Xunit;

namespace Kodosi.HostTests;

public sealed class PushTokenTests(PostgresFixture postgres)
{
    private static readonly string AppleToken = new('b', 64);

    private static async Task<HttpStatusCode> SendAsync(ApiDevice actor, HttpMethod method, object? body = null)
    {
        using var request = await BackendApplication.SignedAsync(actor, method, "/api/me/push-token", body);
        using var response = await actor.Client.SendAsync(request, TestContext.Current.CancellationToken);
        return response.StatusCode;
    }

    private static async Task<List<PushToken>> TokensAsync(BackendApplication app)
    {
        await using var scope = app.Services.CreateAsyncScope();
        return await scope.ServiceProvider.GetRequiredService<KodosiDbContext>().PushTokens.AsNoTracking()
            .ToListAsync(TestContext.Current.CancellationToken);
    }

    [Fact]
    public async Task ATokenBelongsToTheLastDeviceThatGivesItAndAPlatformWithoutSettingsTakesNone()
    {
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken),
            settings: PushKeys.Values(apns: false));
        using var alice = await app.EnrollAsync("alice");
        using var bob = await app.EnrollAsync("bob");
        Assert.Equal(HttpStatusCode.NotFound, await SendAsync(alice, HttpMethod.Put, new { platform = "apns", token = AppleToken, environment = "production" }));
        foreach (var actor in new[] { alice, bob })
            Assert.Equal(HttpStatusCode.NoContent, await SendAsync(actor, HttpMethod.Put, new { platform = "fcm", token = "fcm:token-1" }));
        Assert.Equal(bob.Fixture.DeviceId, Assert.Single(await TokensAsync(app)).DeviceId);
    }

    [Fact]
    public async Task RemovingADeviceOrDeletingTheAccountRemovesItsToken()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var owner = await store.UserAsync("owner");
        var phone = new DeviceFixture(owner.User.Id, "phone-device");
        var issued = DateTimeOffset.UtcNow.AddMinutes(-1).ToUnixTimeMilliseconds();
        var certificate = phone.CertificateBody(owner.Device.Id, issued);
        store.Db.Devices.Add(new Device
        {
            Id = phone.DeviceId, UserId = owner.User.Id, SignerDeviceId = owner.Device.Id, SigningPublicKey = phone.SigningKey, IssuedAtMs = issued,
            Certificate = certificate, CertificateSignature = owner.Fixture.Sign(Proofs.Tagged(DomainTags.DeviceCertV3, certificate)),
        });
        var both = DeviceFixture.ListBody(owner.User.Id, 2, [(owner.Device.Id, owner.Device.Id), (phone.DeviceId, owner.Device.Id)], owner.Device.Id, issued + 1);
        var list = await store.Db.DeviceLists.SingleAsync(x => x.UserId == owner.User.Id, ct);
        (list.Generation, list.Body, list.Signature, list.IssuedAtMs) = (2, both, owner.Fixture.Sign(Proofs.Tagged(DomainTags.DeviceListV1, both)), issued + 1);
        await store.Db.SaveChangesAsync(ct);
        var tokens = new PushTokens(store.Db, PushKeys.Settings());
        await tokens.RegisterAsync(owner.User.Id, phone.DeviceId, new("apns", AppleToken, "production"), ct);
        await tokens.RegisterAsync(owner.User.Id, owner.Device.Id, new("fcm", "fcm:token-1"), ct);
        store.Db.ChangeTracker.Clear();

        var alone = DeviceFixture.ListBody(owner.User.Id, 3, [(owner.Device.Id, owner.Device.Id)], owner.Device.Id, issued + 2);
        await store.Devices.ReplaceListAsync(owner.User.Id, new(Convert.ToBase64String(alone), owner.Fixture.SignedList(alone)), ct);
        Assert.Equal(owner.Device.Id, Assert.Single(await store.Db.PushTokens.AsNoTracking().ToListAsync(ct)).DeviceId);
        await store.Accounts.DeleteSignedInAsync(owner.User, DateTimeOffset.UtcNow, ct);
        Assert.Empty(await store.Db.PushTokens.AsNoTracking().ToListAsync(ct));
    }

    [Fact]
    public async Task ADeliveryRemovesTheTokensThatAppleAndGoogleNoLongerTake()
    {
        var ct = TestContext.Current.CancellationToken;
        var kept = new string('c', 64);
        var apple = new PushHandler(request => request.Uri.AbsolutePath.EndsWith(kept, StringComparison.Ordinal)
            ? (HttpStatusCode.OK, "")
            : (HttpStatusCode.Gone, """{"reason":"Unregistered","timestamp":1}"""));
        var google = new PushHandler(request => request.Uri.Host == "oauth2.googleapis.com"
            ? (HttpStatusCode.OK, """{"access_token":"google-access","expires_in":3599}""")
            : (HttpStatusCode.NotFound, """{"error":{"code":404,"status":"NOT_FOUND","details":[{"@type":"type.googleapis.com/google.firebase.fcm.v1.FcmError","errorCode":"UNREGISTERED"}]}}"""));
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(ct), services =>
        {
            services.AddHttpClient(nameof(Apns)).ConfigurePrimaryHttpMessageHandler(() => apple);
            services.AddHttpClient(nameof(Fcm)).ConfigurePrimaryHttpMessageHandler(() => google);
        }, PushKeys.Values());
        using var alice = await app.EnrollAsync("alice");
        using var bob = await app.EnrollAsync("bob");
        using var carol = await app.EnrollAsync("carol");
        Assert.Equal(HttpStatusCode.NoContent, await SendAsync(alice, HttpMethod.Put, new { platform = "apns", token = AppleToken, environment = "production" }));
        Assert.Equal(HttpStatusCode.NoContent, await SendAsync(bob, HttpMethod.Put, new { platform = "fcm", token = "fcm:token-1" }));
        Assert.Equal(HttpStatusCode.NoContent, await SendAsync(carol, HttpMethod.Put, new { platform = "apns", token = kept, environment = "development" }));

        var clock = new ManualClock();
        var directory = new ConnectionDirectory(clock);
        var alerts = new SessionAlerts(directory, clock, NullLogger<SessionAlerts>.Instance);
        alerts.Follow();
        var delivery = ActivatorUtilities.CreateInstance<PushDelivery>(app.Services, alerts);
        foreach (var actor in new[] { alice, bob, carol })
        {
            await using var host = new DeviceConnection(new FakeSocket(), actor.Fixture.UserId, "computer", directory.Relays, clock, true);
            directory.Register(host);
            directory.Ready(host);
            for (var i = 0; i < 2; i++)
            {
                var session = new Session { Id = Guid.CreateVersion7(), IncarnationId = Guid.CreateVersion7() };
                directory.Host(host, session);
                directory.Share(host, session.Id, session.IncarnationId, new SessionStatus("claude", "blocked", Attention: true));
            }
            clock.Advance(SessionAlerts.Delay);
            List<PushWork> queued = [];
            alerts.QueueDue(work => { queued.Add(work); return true; });
            var work = Assert.Single(queued);
            await delivery.DeliverAsync(work, ct);
            alerts.Finish(work);
        }
        alerts.Unfollow();

        Assert.Equal(carol.Fixture.DeviceId, Assert.Single(await TokensAsync(app)).DeviceId);
        Assert.Equal(3, apple.Sent.Count);
        Assert.Contains("\"interruption-level\":\"active\"", apple.Sent[1].Body, StringComparison.Ordinal);
        Assert.Contains("\"interruption-level\":\"passive\"", apple.Sent[2].Body, StringComparison.Ordinal);
        Assert.DoesNotContain("\"sound\"", apple.Sent[2].Body, StringComparison.Ordinal);
        Assert.Equal("5", apple.Sent[2].Headers["apns-priority"]);
        var sent = Assert.Single(google.Sent, sent => sent.Uri.Host == "fcm.googleapis.com");
        Assert.Contains(":blocked::1", sent.Body, StringComparison.Ordinal);
        Assert.Contains(":blocked::0", sent.Body, StringComparison.Ordinal);
    }
}
