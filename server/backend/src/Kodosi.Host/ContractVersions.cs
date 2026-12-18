namespace Kodosi;

internal static class ContractVersions
{
    public const int Api = 47;
    public const int OldestApi = 47;
    public const int Auth = 1;
    public const int TerminalConnection = 29;
    public const int OldestTerminalConnection = 29;

    public static object Report() => new
    {
        status = "ok",
        apiContractVersion = Api,
        oldestApiContractVersion = OldestApi,
        authContractVersion = Auth,
        terminalConnectionProtocolVersion = TerminalConnection,
        oldestTerminalConnectionProtocolVersion = OldestTerminalConnection,
    };
}
