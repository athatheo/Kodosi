using System.Net;
using System.Net.Http.Headers;
using System.Security.Claims;
using System.Text.Json;
using Kodosi.Accounts;
using Kodosi.Data;
using Microsoft.AspNetCore.Http;
using Microsoft.EntityFrameworkCore;
using Microsoft.Extensions.Configuration;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Logging.Abstractions;
using Xunit;

namespace Kodosi.HostTests;

public sealed class AccountDeletionTests(PostgresFixture postgres)
{
    private static readonly Dictionary<string, string?> SignInService = new()
    {
        ["Auth:AccountDeletion:ClientId"] = "kodosi-backend",
        ["Auth:AccountDeletion:ClientSecret"] = "test-secret",
        ["Auth:AccountDeletion:AdminUrl"] = "http://127.0.0.1:18084",
    };

    private static DefaultHttpContext SignedIn(string subject, DateTimeOffset at) => new()
    {
        User = new ClaimsPrincipal(new ClaimsIdentity([
            new Claim("iss", BackendApplication.Issuer), new Claim("sub", subject), new Claim("preferred_username", subject),
            new Claim("auth_time", at.ToUnixTimeSeconds().ToString(), ClaimValueTypes.Integer64)
        ], "test"))
    };

    [Fact]
    public async Task UpgradingRemovesOrphanMessagesButPreservesSharedWorkAndLiveAuthors()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var db = PostgresFixture.Context(await postgres.CreateEmptyDatabaseAsync(ct));
        await db.Database.MigrateAsync("20261225015839_FollowChangedNames", ct);
        var owner = Guid.CreateVersion7();
        var gone = Guid.CreateVersion7();
        var project = Guid.CreateVersion7();
        db.Users.Add(new User { Id = owner, Handle = "owner", Subject = "owner", Issuer = BackendApplication.Issuer });
        await db.SaveChangesAsync(ct);
        await db.Database.ExecuteSqlAsync($"""
            INSERT INTO projects ("Id", "OwnerUserId", "Name", "Dosi", "Speech", "Notes", "KeyVersion", "ContentBytes", "ContentSequence", "HistoryTrimmed")
            VALUES ({project}, {owner}, 'shared', false, false, false, 1, 12, 4, false)
            """, ct);
        var sequence = 0;
        foreach (var (kind, author) in new[] { ("message", gone), ("message", owner), ("task", gone), ("message", gone) })
        {
            sequence++;
            db.ProjectItems.Add(new ProjectItem
            {
                ProjectId = project, Id = Guid.CreateVersion7(), UserId = author, Kind = kind, Sequence = sequence,
                Position = sequence, Version = 1, Body = [1, 2], Signature = [3]
            });
        }
        await db.SaveChangesAsync(ct);
        await DatabaseSetup.MigrateAsync(db, ct);
        var room = await db.Projects.SingleAsync(ct);
        Assert.Equal(5, room.ContentSequence);
        Assert.Equal(5, room.LastMessagePurgeSequence);
        Assert.Equal(6, room.ContentBytes);
        var remaining = await db.ProjectItems.OrderBy(x => x.Sequence).Select(x => x.Sequence).ToArrayAsync(ct);
        Assert.Equal([2L, 3L], remaining);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task DeletionRemovesOnlyTheAuthorsMessagesEvenAfterLeaving(bool fromFeed)
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var db = store.Db;
        var before = DateTimeOffset.UtcNow.AddMinutes(-1);
        var author = await new CurrentUser(db, TimeProvider.System).GetAsync(SignedIn("leaving", before), ct);
        var owner = await store.UserWithoutDeviceAsync("owner");
        var project = Guid.CreateVersion7();
        db.Projects.Add(new Project { Id = project, OwnerUserId = owner.Id, ContentSequence = 3, ContentBytes = 9 });
        if (!fromFeed) db.ProjectMembers.Add(new ProjectMember { ProjectId = project, UserId = author.Id });
        ProjectItem Add(string kind, Guid user, int n) => new()
        {
            ProjectId = project, Id = Guid.CreateVersion7(), UserId = user, Kind = kind, Sequence = n,
            Position = n, Version = 1, Body = [1, 2], Signature = [3]
        };
        db.ProjectItems.AddRange(Add("message", author.Id, 1), Add("message", owner.Id, 2), Add("task", author.Id, 3));
        db.Reports.AddRange(new ContentReport { ReporterId = author.Id, Id = Guid.CreateVersion7(), Kind = "image" },
            new ContentReport { ReporterId = owner.Id, Id = Guid.CreateVersion7(), Kind = "person", Username = author.Handle });
        await db.SaveChangesAsync(ct);
        if (fromFeed) await store.Accounts.ForgetAsync(author.Issuer, author.Subject, DateTimeOffset.UtcNow, ct);
        else await store.Accounts.DeleteSignedInAsync(author, before, ct);
        db.ChangeTracker.Clear();
        var room = await db.Projects.SingleAsync(ct);
        Assert.Equal(4, room.ContentSequence);
        Assert.Equal(4, room.LastMessagePurgeSequence);
        Assert.Equal(6, room.ContentBytes);
        var remaining = await db.ProjectItems.OrderBy(x => x.Sequence).Select(x => x.Sequence).ToArrayAsync(ct);
        Assert.Equal([2L, 3L], remaining);
        Assert.Empty(await db.Reports.ToListAsync(ct));
    }

    [Fact]
    public async Task ADeletedAccountRefusesEarlierSignInsAndALaterSignInStartsFresh()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var store = await TestStore.CreateAsync(postgres);
        var before = DateTimeOffset.UtcNow.AddMinutes(-2);
        var account = await new CurrentUser(store.Db, TimeProvider.System).GetAsync(SignedIn("leaving", before), ct);
        await store.Accounts.DeleteSignedInAsync(account, before, ct);
        store.Db.ChangeTracker.Clear();
        var refused = await Assert.ThrowsAsync<ApiException>(() => new CurrentUser(store.Db, TimeProvider.System).GetAsync(SignedIn("leaving", before), ct));
        Assert.Equal(410, refused.Status);
        Assert.Empty(await store.Db.Users.ToListAsync(ct));
        var fresh = await new CurrentUser(store.Db, TimeProvider.System).GetAsync(SignedIn("leaving", DateTimeOffset.UtcNow.AddSeconds(5)), ct);
        Assert.NotEqual(account.Id, fresh.Id);
        var stale = await Assert.ThrowsAsync<ApiException>(() => new CurrentUser(store.Db, TimeProvider.System).GetAsync(SignedIn("leaving", before), ct));
        Assert.Equal(410, stale.Status);
    }

    [Fact]
    public async Task ADeletedAccountIsForgottenAfterThirtyDays()
    {
        var ct = TestContext.Current.CancellationToken;
        var clock = new ManualClock();
        await using var app = BackendApplication.WithClock(await postgres.CreateDatabaseAsync(ct), clock);
        var scopes = app.Services.GetRequiredService<IServiceScopeFactory>();
        await using (var scope = scopes.CreateAsyncScope())
            await scope.ServiceProvider.GetRequiredService<AccountService>().ForgetAsync(BackendApplication.Issuer, "gone", clock.GetUtcNow(), ct);
        using var cleanup = new Kodosi.Data.DataCleanup(scopes, clock, NullLogger<Kodosi.Data.DataCleanup>.Instance);
        clock.Advance(TimeSpan.FromDays(30) - TimeSpan.FromMinutes(1));
        await cleanup.RunAsync(ct);
        await using (var scope = scopes.CreateAsyncScope())
            Assert.Single(await scope.ServiceProvider.GetRequiredService<Kodosi.Data.KodosiDbContext>().DeletedAccounts.ToListAsync(ct));
        clock.Advance(TimeSpan.FromMinutes(2));
        await cleanup.RunAsync(ct);
        await using (var scope = scopes.CreateAsyncScope())
            Assert.Empty(await scope.ServiceProvider.GetRequiredService<Kodosi.Data.KodosiDbContext>().DeletedAccounts.ToListAsync(ct));
    }

    [Fact]
    public async Task TheFeedDeletesWhatTheSignInServiceDeletedAndOnlyThat()
    {
        var ct = TestContext.Current.CancellationToken;
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(ct));
        using var leaving = await app.EnrollAsync("leaving");
        using var removed = await app.EnrollAsync("removed-by-admin");
        using var staying = await app.EnrollAsync("staying");
        var deletedAt = DateTimeOffset.UtcNow.AddSeconds(-5);
        var keycloak = new FakeKeycloak();
        keycloak.UserEvents.Add(new { id = "invalid", time = "unknown", type = "DELETE_ACCOUNT", userId = "staying" });
        keycloak.AdminEvents.Add(new { id = "out-of-range", time = long.MaxValue, resourcePath = "users/staying" });
        keycloak.UserEvents.Add(new { id = "e1", time = deletedAt.ToUnixTimeMilliseconds(), type = "DELETE_ACCOUNT", userId = "leaving" });
        keycloak.AdminEvents.Add(new { id = "a1", time = deletedAt.ToUnixTimeMilliseconds(), operationType = "DELETE", resourceType = "USER", resourcePath = "users/removed-by-admin" });
        keycloak.AdminEvents.Add(new { id = "a2", time = deletedAt.ToUnixTimeMilliseconds(), operationType = "DELETE", resourceType = "USER", resourcePath = "users/staying/credentials/key" });
        var settings = AccountDeletionSettings.From(new ConfigurationBuilder().AddInMemoryCollection(
            new Dictionary<string, string?> { ["Auth:Authority"] = BackendApplication.Issuer }.Concat(SignInService)).Build());
        var scopes = app.Services.GetRequiredService<IServiceScopeFactory>();
        using var feed = new AccountDeletionFeed(scopes, new Clients(keycloak), settings, TimeProvider.System, NullLogger<AccountDeletionFeed>.Instance);

        await feed.RunAsync(ct);
        await feed.RunAsync(ct);

        Assert.Equal(["Bearer " + FakeKeycloak.AccessToken], keycloak.Authorizations.Distinct());
        Assert.Equal(1, keycloak.TokenRequests);
        Assert.All(keycloak.Reads, read => Assert.StartsWith("http://127.0.0.1:18084/admin/realms/kodosi/", read));
        await using (var scope = scopes.CreateAsyncScope())
        {
            var db = scope.ServiceProvider.GetRequiredService<Kodosi.Data.KodosiDbContext>();
            Assert.Equal("staying", (await db.Users.SingleAsync(ct)).Subject);
            var remembered = await db.DeletedAccounts.OrderBy(x => x.Subject).ToListAsync(ct);
            Assert.Equal(["leaving", "removed-by-admin"], remembered.Select(x => x.Subject));
            Assert.All(remembered, x => Assert.Equal(deletedAt.ToUnixTimeMilliseconds(), x.DeletedAt.ToUnixTimeMilliseconds()));
        }
        using var gone = await leaving.Client.GetAsync("/api/me", ct);
        Assert.Equal(HttpStatusCode.Gone, gone.StatusCode);
        using var kept = await staying.Client.GetAsync("/api/me", ct);
        Assert.Equal(HttpStatusCode.OK, kept.StatusCode);

        // A feed restart reads the same events again, including another
        // delivery for the deleted identity under a different event ID.
        using var fresh = app.CreateClient();
        fresh.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer",
            app.Token("leaving", authenticatedAt: deletedAt.AddSeconds(3)));
        async Task<Guid> AccountAsync() => (await fresh.GetFromJsonAsync<JsonElement>("/api/me", ct)).GetProperty("id").GetGuid();
        var replacement = await AccountAsync();
        Assert.NotEqual(leaving.Fixture.UserId, replacement);
        keycloak.UserEvents.Add(new { id = "e2", time = deletedAt.AddMinutes(-1).ToUnixTimeMilliseconds(), type = "DELETE_ACCOUNT", userId = "leaving" });
        using var restarted = new AccountDeletionFeed(scopes, new Clients(keycloak), settings, TimeProvider.System, NullLogger<AccountDeletionFeed>.Instance);
        await restarted.RunAsync(ct);
        Assert.Equal(replacement, await AccountAsync());
        keycloak.UserEvents.Add(new { id = "e3", time = deletedAt.AddSeconds(4).ToUnixTimeMilliseconds(), type = "DELETE_ACCOUNT", userId = "leaving" });
        await restarted.RunAsync(ct);
        using var deletedAgain = await fresh.GetAsync("/api/me", ct);
        Assert.Equal(HttpStatusCode.Gone, deletedAgain.StatusCode);
    }

    private sealed class Clients(HttpMessageHandler handler) : IHttpClientFactory
    {
        public HttpClient CreateClient(string name) => new(handler, disposeHandler: false);
    }

    private sealed class FakeKeycloak : HttpMessageHandler
    {
        public static readonly string AccessToken = "eyJ" + new string('k', 1400);
        public List<object> UserEvents { get; } = [];
        public List<object> AdminEvents { get; } = [];
        public List<string> Authorizations { get; } = [];
        public List<string> Reads { get; } = [];
        public int TokenRequests { get; private set; }

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            var path = request.RequestUri!.AbsolutePath;
            if (path == "/realms/kodosi/protocol/openid-connect/token")
            {
                var form = System.Web.HttpUtility.ParseQueryString(await request.Content!.ReadAsStringAsync(cancellationToken));
                Assert.Equal(("client_credentials", "kodosi-backend", "test-secret", "kc-admin-api"), (form["grant_type"], form["client_id"], form["client_secret"], form["scope"]));
                TokenRequests++;
                return JsonContent(new { access_token = AccessToken, expires_in = 300 });
            }
            Reads.Add(request.RequestUri.ToString());
            Authorizations.Add(request.Headers.Authorization?.ToString() ?? "");
            var query = System.Web.HttpUtility.ParseQueryString(request.RequestUri.Query);
            Assert.Matches(@"^\d{4}-\d{2}-\d{2}$", query["dateFrom"]);
            var items = query["first"] == "0"
                ? path.EndsWith("/admin-events", StringComparison.Ordinal) ? AdminEvents : UserEvents
                : [];
            return JsonContent(items);
        }

        private static HttpResponseMessage JsonContent(object body) => new(HttpStatusCode.OK)
        {
            Content = new StringContent(JsonSerializer.Serialize(body), new MediaTypeHeaderValue("application/json"))
        };
    }
}
