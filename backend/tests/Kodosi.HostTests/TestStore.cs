using Kodosi.Data;
using Kodosi.Devices;
using Kodosi.Friends;
using Kodosi.TerminalConnections;
using Kodosi.Projects;
using Kodosi.Plans;
using Kodosi.Security;
using Kodosi.Sessions;
using Microsoft.EntityFrameworkCore;
using Xunit;

namespace Kodosi.HostTests;

internal sealed class TestStore : IAsyncDisposable
{
    private TestStore(KodosiDbContext db) { Db = db; }
    public KodosiDbContext Db { get; }
    public ConnectionDirectory Connections { get; } = new(TimeProvider.System);
    public DeviceSessions DeviceSessions { get; } = new(TimeProvider.System);
    public PlanCatalog Plans { get; set; } = PlanCatalog.None;
    public DeviceService Devices => new(Db, Connections, DeviceSessions, TimeProvider.System, Plans);
    public Kodosi.Accounts.AccountService Accounts => new(Db, Connections, DeviceSessions, Gate, TimeProvider.System);
    public Kodosi.Admission.AccountGate Gate { get; } = new();
    public FriendService Friends => new(Db, Connections, TimeProvider.System, Plans, Names);
    public NameChecks Names => new(Db, Connections, DeviceSessions, TimeProvider.System);
    public ProjectService Projects => new(Db, Connections, Friends, TimeProvider.System, Devices, Plans);
    public SessionService Sessions => new(Db, Connections, Projects, TimeProvider.System, Plans);

    public static async Task<TestStore> CreateAsync(PostgresFixture postgres) =>
        new(PostgresFixture.Context(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken)));
    public TestStore Fork(params Microsoft.EntityFrameworkCore.Diagnostics.IInterceptor[] interceptors) =>
        new(new KodosiDbContext(new DbContextOptionsBuilder<KodosiDbContext>()
            .UseNpgsql(Db.Database.GetConnectionString()).AddInterceptors(interceptors).Options)) { Plans = Plans };
    public async Task AssertWaitsForALockAsync(Task work)
    {
        using var limit = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken);
        limit.CancelAfter(TimeSpan.FromSeconds(10));
        var ct = limit.Token;
        while (!work.IsCompleted && !await Db.Database
                   .SqlQuery<bool>($"SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock') AS \"Value\"")
                   .SingleAsync(ct))
            await Task.Delay(10, ct);
        Assert.False(work.IsCompleted);
    }
    public async Task<string> KeyProjectAsync(Guid project, long version = 1)
    {
        var body = System.Text.Encoding.UTF8.GetBytes($"key state {version} of {project}");
        Db.ProjectKeyStates.Add(new ProjectKeyState { ProjectId = project, Version = version, Epoch = 1, Body = body, Signature = new byte[IdentityWireFormat.MlDsa65SignatureLength] });
        await Db.SaveChangesAsync(TestContext.Current.CancellationToken);
        return Convert.ToHexStringLower(System.Security.Cryptography.SHA256.HashData(body));
    }

    public async Task<TestUser> UserAsync(string handle)
    {
        var user = new User
        {
            Id = Guid.CreateVersion7(),
            Issuer = "https://test.example/",
            Subject = handle,
            Handle = handle,
            DisplayName = handle,
            IdentityIncarnationId = Guid.CreateVersion7()
        };
        var fixture = new DeviceFixture(user.Id, $"{handle}-device");
        var issued = DateTimeOffset.UtcNow.AddMinutes(-1).ToUnixTimeMilliseconds();
        var cert = fixture.CertificateBody(fixture.DeviceId, issued);
        var list = DeviceFixture.ListBody(user.Id, 1, [(fixture.DeviceId, fixture.DeviceId)], fixture.DeviceId, issued);
        var device = new Device
        {
            Id = fixture.DeviceId,
            UserId = user.Id,
            SignerDeviceId = fixture.DeviceId,
            SigningPublicKey = fixture.SigningKey,
            Certificate = cert,
            CertificateSignature = fixture.Sign(Proofs.Tagged(DomainTags.DeviceCertV3, cert)),
            IssuedAtMs = issued
        };
        Db.Users.Add(user); Db.Devices.Add(device); Db.DeviceLists.Add(new DeviceList
        {
            UserId = user.Id,
            Generation = 1,
            Body = list,
            Signature = fixture.Sign(Proofs.Tagged(DomainTags.DeviceListV1, list)),
            IssuedAtMs = issued
        });
        await Db.SaveChangesAsync(TestContext.Current.CancellationToken); return new(user, fixture, device);
    }
    public async ValueTask DisposeAsync()
    {
        Connections.StopAll(); await Db.DisposeAsync();
    }
}

internal sealed record TestUser(User User, DeviceFixture Fixture, Device Device)
{
    public ApprovedDevice Approved => ApprovedDevice.From(Device);

    public SessionService.ProjectChoiceWrite ProjectChoice(Guid terminal, Guid incarnation, Guid? project, long sequence, string history = "") =>
        new(Device.Id, sequence, Convert.ToBase64String(Fixture.Sign(Proofs.TerminalProject(User.Id, terminal, incarnation, project, history, sequence, Device.Id))), history);
}
