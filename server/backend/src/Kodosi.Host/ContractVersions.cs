namespace Kodosi;

internal static class ContractVersions
{
    public const int Api = 49;
    public const int OldestApi = 49;
    public const int Auth = 1;
    public const int TerminalConnection = 30;
    public const int OldestTerminalConnection = 30;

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
