using Kodosi.Data;
using Microsoft.EntityFrameworkCore;
using Npgsql;
using Testcontainers.PostgreSql;
using Xunit;

namespace Kodosi.HostTests;

[CollectionDefinition("PostgreSQL")]
public sealed class PostgresCollection : ICollectionFixture<PostgresFixture>;

public sealed class PostgresFixture : IAsyncLifetime
{
    private const string Migrated = "migrated";
    private readonly PostgreSqlContainer container = new PostgreSqlBuilder("postgres:19.0-alpine@sha256:8b0ff4cdf221f0c53d7fcda681d3b461be725c492cd881c5ec9c0ad25023f188").Build();

    public async ValueTask InitializeAsync()
    {
        var ct = TestContext.Current.CancellationToken;
        await container.StartAsync(ct);
        await FirstConnectionAsync(ct);
        await ExecuteAsync($"CREATE DATABASE {Migrated}", ct);
        // PostgreSQL copies a database only while no session is connected to it, so this connection is not pooled.
        await using var db = Context(new NpgsqlConnectionStringBuilder(ConnectionTo(Migrated)) { Pooling = false }.ConnectionString);
        await DatabaseSetup.MigrateAsync(db, ct);
    }

    // PostgreSQL can cut a connection that comes right after the container reports ready.
    private async Task FirstConnectionAsync(CancellationToken ct)
    {
        for (var attempt = 0; ; attempt++)
        {
            try { await ExecuteAsync("SELECT 1", ct); return; }
            catch (NpgsqlException) when (attempt < 100) { await Task.Delay(100, ct); }
        }
    }

    public ValueTask DisposeAsync() => container.DisposeAsync();

    public Task<string> CreateDatabaseAsync(CancellationToken ct) => CreateAsync($"TEMPLATE {Migrated}", ct);

    public Task<string> CreateEmptyDatabaseAsync(CancellationToken ct) => CreateAsync("", ct);

    private async Task<string> CreateAsync(string options, CancellationToken ct)
    {
        var name = "test_" + Guid.NewGuid().ToString("N");
        await ExecuteAsync($"CREATE DATABASE {name} {options}", ct);
        return ConnectionTo(name);
    }

    private async Task ExecuteAsync(string sql, CancellationToken ct)
    {
        await using var connection = new NpgsqlConnection(container.GetConnectionString());
        await connection.OpenAsync(ct);
        await using var command = new NpgsqlCommand(sql, connection);
        await command.ExecuteNonQueryAsync(ct);
    }

    private string ConnectionTo(string database) => new NpgsqlConnectionStringBuilder(container.GetConnectionString()) { Database = database }.ConnectionString;

    public static KodosiDbContext Context(string connection) => new(new DbContextOptionsBuilder<KodosiDbContext>().UseNpgsql(connection).Options);
}
