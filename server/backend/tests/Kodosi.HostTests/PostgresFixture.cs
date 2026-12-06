using Kodosi.Data;
using Microsoft.EntityFrameworkCore;
using Npgsql;
using Testcontainers.PostgreSql;
using Xunit;

[assembly: AssemblyFixture(typeof(Kodosi.HostTests.PostgresFixture))]

namespace Kodosi.HostTests;

public sealed class PostgresFixture : IAsyncLifetime
{
    private const string Migrated = "migrated";
    private readonly SemaphoreSlim createLock = new(1, 1);
    private readonly PostgreSqlContainer container = new PostgreSqlBuilder("postgres:19.0-alpine@sha256:8b0ff4cdf221f0c53d7fcda681d3b461be725c492cd881c5ec9c0ad25023f188")
        .WithCommand("-c", "max_connections=300", "-c", "fsync=off", "-c", "synchronous_commit=off", "-c", "full_page_writes=off")
        .Build();

    public async ValueTask InitializeAsync()
    {
        var ct = TestContext.Current.CancellationToken;
        await container.StartAsync(ct);
        await FirstConnectionAsync(ct);
        await ExecuteAsync($"CREATE DATABASE {Migrated}", ct);
        await using var db = Context(new NpgsqlConnectionStringBuilder(ConnectionTo(Migrated)) { Pooling = false }.ConnectionString);
        await DatabaseSetup.MigrateAsync(db, ct);
    }

    private async Task FirstConnectionAsync(CancellationToken ct)
    {
        for (var attempt = 0; ; attempt++)
        {
            try { await ExecuteAsync("SELECT 1", ct); return; }
            catch (NpgsqlException) when (attempt < 100) { await Task.Delay(100, ct); }
        }
    }

    public async ValueTask DisposeAsync()
    {
        createLock.Dispose();
        await container.DisposeAsync();
    }

    public Task<string> CreateDatabaseAsync(CancellationToken ct) => CreateAsync($"TEMPLATE {Migrated}", ct);

    public Task<string> CreateEmptyDatabaseAsync(CancellationToken ct) => CreateAsync("", ct);

    private async Task<string> CreateAsync(string options, CancellationToken ct)
    {
        var name = "test_" + Guid.NewGuid().ToString("N");
        await createLock.WaitAsync(ct);
        try { await ExecuteAsync($"CREATE DATABASE {name} {options}", ct); }
        finally { createLock.Release(); }
        return ConnectionTo(name);
    }

    private async Task ExecuteAsync(string sql, CancellationToken ct)
    {
        await using var connection = new NpgsqlConnection(container.GetConnectionString());
        await connection.OpenAsync(ct);
        await using var command = new NpgsqlCommand(sql, connection);
        await command.ExecuteNonQueryAsync(ct);
    }

    private string ConnectionTo(string database) => new NpgsqlConnectionStringBuilder(container.GetConnectionString()) { Database = database, MaxPoolSize = 4 }.ConnectionString;

    public static KodosiDbContext Context(string connection) => new(new DbContextOptionsBuilder<KodosiDbContext>().UseNpgsql(connection).Options);
}
