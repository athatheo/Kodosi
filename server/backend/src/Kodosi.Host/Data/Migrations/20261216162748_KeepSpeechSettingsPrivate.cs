using Microsoft.EntityFrameworkCore.Migrations;

#nullable disable

namespace Kodosi.Data.Migrations;

/// <inheritdoc />
public partial class _20261216162748_KeepSpeechSettingsPrivate : Migration
{
    /// <inheritdoc />
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.AddColumn<bool>(
            name: "Speech",
            table: "projects",
            type: "boolean",
            nullable: false,
            defaultValue: false);

        migrationBuilder.CreateIndex(
            name: "IX_projects_Speech_OwnerUserId",
            table: "projects",
            columns: new[] { "Speech", "OwnerUserId" },
            unique: true,
            filter: "\"Speech\"");
    }

    /// <inheritdoc />
    protected override void Down(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.DropIndex(
            name: "IX_projects_Speech_OwnerUserId",
            table: "projects");

        migrationBuilder.DropColumn(
            name: "Speech",
            table: "projects");
    }
}
