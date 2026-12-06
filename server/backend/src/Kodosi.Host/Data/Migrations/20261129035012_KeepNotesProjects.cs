using Microsoft.EntityFrameworkCore.Migrations;

#nullable disable

namespace Kodosi.Data.Migrations;

/// <inheritdoc />
public partial class _20261129035012_KeepNotesProjects : Migration
{
    /// <inheritdoc />
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.AddColumn<bool>(
            name: "Notes",
            table: "projects",
            type: "boolean",
            nullable: false,
            defaultValue: false);

        migrationBuilder.CreateIndex(
            name: "IX_projects_Notes_OwnerUserId",
            table: "projects",
            columns: new[] { "Notes", "OwnerUserId" },
            unique: true,
            filter: "\"Notes\"");
    }

    /// <inheritdoc />
    protected override void Down(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.DropIndex(
            name: "IX_projects_Notes_OwnerUserId",
            table: "projects");

        migrationBuilder.DropColumn(
            name: "Notes",
            table: "projects");
    }
}
