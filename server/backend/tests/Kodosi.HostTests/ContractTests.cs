using System.Buffers.Binary;
using System.Reflection;
using System.Text.Json;
using System.Text.RegularExpressions;
using Kodosi.Accounts;
using Kodosi.Projects;
using Kodosi.Plans;
using Kodosi.Security;
using Kodosi.TerminalConnections;
using Microsoft.AspNetCore.Authorization;
using Microsoft.AspNetCore.Routing;
using Microsoft.Extensions.DependencyInjection;
using Xunit;

namespace Kodosi.HostTests;

public sealed partial class ContractTests(PostgresFixture postgres)
{
    private static readonly HashSet<string> SignInOnly =
    [
        "GET /api/me", "DELETE /api/me", "POST /api/me/devices/challenge", "POST /api/me/device-sessions", "POST /api/me/devices",
        "GET /api/me/identity", "POST /api/me/identity/reset", "GET /api/me/identity/reset", "DELETE /api/me/identity/reset/{requestId}",
        "POST /api/devices/link/init", "POST /api/devices/link/poll",
        "POST /api/devices/link/ack", "DELETE /api/devices/link/requests/{requestId}", "GET /api/me/recovery-key", "POST /api/me/devices/recover",
    ];

    [GeneratedRegex(@"\{(\w+):[^}]+\}")]
    private static partial Regex RouteConstraint();

    private static JsonElement Contract(string file)
    {
        var directory = new DirectoryInfo(AppContext.BaseDirectory);
        while (directory is not null && !File.Exists(Path.Combine(directory.FullName, "protocol", file))) directory = directory.Parent;
        Assert.NotNull(directory);
        return JsonElement.Parse(File.ReadAllBytes(Path.Combine(directory.FullName, "protocol", file)));
    }

    private static List<(string Route, RouteEndpoint Endpoint)> Routes(BackendApplication app) =>
        app.Services.GetRequiredService<EndpointDataSource>().Endpoints.OfType<RouteEndpoint>()
            .SelectMany(endpoint => (endpoint.Metadata.GetMetadata<IHttpMethodMetadata>()?.HttpMethods ?? []).Select(method =>
                ($"{method} {RouteConstraint().Replace(endpoint.RoutePattern.RawText!, "{$1}").TrimEnd('/')}", endpoint)))
            .ToList();

    [Fact]
    public async Task TheServerHasTheVersionsLimitsAndRoutesOfItsContracts()
    {
        var api = Contract("backend-api.json");
        var connections = Contract("terminal-connections.json");
        Assert.Equal(ContractVersions.Api, api.GetProperty("apiContractVersion").GetInt32());
        Assert.Equal(ContractVersions.OldestApi, api.GetProperty("oldestApiContractVersion").GetInt32());
        Assert.Equal(ContractVersions.Auth, api.GetProperty("authContractVersion").GetInt32());
        Assert.Equal(ContractVersions.TerminalConnection, connections.GetProperty("terminalConnectionProtocolVersion").GetInt32());
        Assert.Equal(ContractVersions.OldestTerminalConnection, connections.GetProperty("oldestTerminalConnectionProtocolVersion").GetInt32());
        var project = api.GetProperty("projectContent").GetProperty("limits");
        Assert.Equal(ProjectService.MaximumItemBytes, project.GetProperty("itemBytes").GetInt32());
        Assert.Equal(ProjectService.MaximumDosiMessageBytes, api.GetProperty("dosi").GetProperty("messageBytes").GetInt32());
        Assert.Equal(ProjectService.MaximumNoteBytes, api.GetProperty("notes").GetProperty("itemBytes").GetInt32());
        Assert.Equal(ProjectService.MaximumSpeechBytes, api.GetProperty("speech").GetProperty("itemBytes").GetInt32());
        Assert.Equal(ProjectService.NotesProjectBytes, api.GetProperty("notes").GetProperty("projectBytes").GetInt64());
        Assert.Equal(PlanLimits.Safety.ProjectPeople, project.GetProperty("people").GetInt32());
        Assert.Equal(ProjectService.MaxProjectRecipients, project.GetProperty("recipients").GetInt32());
        var pipes = connections.GetProperty("pipes");
        Assert.Equal(ConnectionEndpoints.MessageBytes, pipes.GetProperty("messageMaxBytes").GetInt32());
        Assert.Equal(ConnectionDirectory.MaximumSessionPipes, pipes.GetProperty("viewersMax").GetInt32());
        Assert.Equal(ConnectionDirectory.MaximumDevicePipes, pipes.GetProperty("deviceMax").GetInt32());
        Assert.Equal(ConnectionDirectory.MaximumCalls, pipes.GetProperty("callsMax").GetInt32());
        var presence = connections.GetProperty("presence");
        Assert.Equal(ConnectionDirectory.PresenceLease, TimeSpan.FromSeconds(presence.GetProperty("leaseSeconds").GetInt32()));
        Assert.Equal(ConnectionDirectory.PresenceGrace, TimeSpan.FromSeconds(presence.GetProperty("graceSeconds").GetInt32()));
        Assert.Equal(ConnectionDirectory.RelayGrace, TimeSpan.FromSeconds(connections.GetProperty("relay").GetProperty("graceSeconds").GetInt32()));

        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken));
        var routes = Routes(app).Select(x => x.Route).ToList();
        var promised = api.GetProperty("routes").EnumerateObject().SelectMany(x => x.Value.EnumerateArray()).Select(x => x.GetString()!);
        Assert.Equal(promised.Order(), routes.Where(x => x.Contains(" /api/", StringComparison.Ordinal)).Order());
        Assert.Contains("GET " + connections.GetProperty("routes").GetProperty("device").GetString(), routes);
        Assert.Equal(routes.Count, routes.Distinct().Count());
    }

    [Fact]
    public void TheSessionProjectProofHasTheBytesOfTheSharedVector()
    {
        var vector = Contract("crypto-domains.json").GetProperty("deviceProofPreimageVectors").GetProperty("terminalProjectV2");
        Guid Id(string name) => Guid.Parse(vector.GetProperty(name).GetString()!);
        var bytes = Proofs.SessionProject(Id("ownerId"), Id("terminalId"), Id("incarnationId"), Id("projectId"),
            vector.GetProperty("history").GetString()!, vector.GetProperty("sequence").GetInt64(), vector.GetProperty("deviceId").GetString()!);
        Assert.Equal(vector.GetProperty("preimageHex").GetString(), Convert.ToHexStringLower(bytes));
    }

    [Fact]
    public void ARelayBindHasTheBytesOfTheSharedVector()
    {
        var vector = Contract("terminal-connections.json").GetProperty("relay").GetProperty("bindVector");
        var bind = Convert.FromHexString(vector.GetProperty("bindHex").GetString()!);
        Assert.Equal(UdpRelay.BindBytes, bind.Length);
        Assert.Equal(UdpRelay.Bind, bind[0]);
        Assert.Equal(Convert.ToUInt64(vector.GetProperty("allocationHex").GetString(), 16), UdpRelay.Id(bind));
        Assert.Equal(vector.GetProperty("slot").GetInt32(), bind[UdpRelay.HeaderBytes]);
        Assert.Equal(vector.GetProperty("time").GetInt64(), BinaryPrimitives.ReadInt64BigEndian(bind.AsSpan(UdpRelay.HeaderBytes + 1)));
        Assert.True(UdpRelay.Signed(bind, Convert.FromHexString(vector.GetProperty("secretHex").GetString()!)));
    }

    [Fact]
    public void TheSessionCloseProofHasTheBytesOfTheSharedVector()
    {
        var vector = Contract("crypto-domains.json").GetProperty("deviceProofPreimageVectors").GetProperty("terminalCloseV1");
        Guid Id(string name) => Guid.Parse(vector.GetProperty(name).GetString()!);
        var bytes = Proofs.SessionClose(Id("ownerId"), Id("terminalId"), Id("incarnationId"), Id("userId"), vector.GetProperty("deviceId").GetString()!);
        Assert.Equal(vector.GetProperty("preimageHex").GetString(), Convert.ToHexStringLower(bytes));
    }

    [Fact]
    public async Task EachRequestProvesAnApprovedDeviceExceptTheRequestsThatSetUpADevice()
    {
        await using var app = new BackendApplication(await postgres.CreateDatabaseAsync(TestContext.Current.CancellationToken));
        var checkedRoutes = 0;
        foreach (var (route, endpoint) in Routes(app))
        {
            var parameters = endpoint.Metadata.OfType<MethodInfo>().Single().GetParameters().Select(x => x.ParameterType).ToArray();
            var device = parameters.Contains(typeof(DeviceCaller)) || parameters.Contains(typeof(RenewingDevice));
            var signedIn = parameters.Contains(typeof(SignedIn));
            var authorized = endpoint.Metadata.GetMetadata<IAuthorizeData>() is not null;
            if (route.StartsWith("GET /health/", StringComparison.Ordinal))
            {
                Assert.False(device || signedIn || authorized, route);
                continue;
            }
            Assert.True(authorized, route);
            if (route == "GET /ws/device") continue;
            Assert.True(device != signedIn, route);
            Assert.Equal(SignInOnly.Contains(route), signedIn);
            checkedRoutes++;
        }
        Assert.True(checkedRoutes > SignInOnly.Count);
    }
}
