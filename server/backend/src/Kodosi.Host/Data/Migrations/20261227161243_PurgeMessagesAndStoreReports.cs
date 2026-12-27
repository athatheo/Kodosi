using System;
using Microsoft.EntityFrameworkCore.Migrations;

#nullable disable

namespace Kodosi.Data.Migrations;

/// <inheritdoc />
public partial class _20261227161243_PurgeMessagesAndStoreReports : Migration
{
    /// <inheritdoc />
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.AddColumn<long>(
            name: "LastMessagePurgeSequence",
            table: "projects",
            type: "bigint",
            nullable: false,
            defaultValue: 0L);

        // Use original author IDs to identify posts left by deleted accounts. Handles and current
        // membership can change.
        migrationBuilder.Sql("""
            WITH removed AS (
                DELETE FROM project_items i USING projects p
                WHERE i."ProjectId" = p."Id" AND i."Kind" = 'message'
                  AND NOT (p."Dosi" OR p."Notes" OR p."Speech")
                  AND NOT EXISTS (SELECT 1 FROM users u WHERE u."Id" = i."UserId")
                RETURNING i."ProjectId", octet_length(i."Body") + octet_length(i."Signature") AS bytes
            )
            UPDATE projects p
            SET "ContentBytes" = p."ContentBytes" - r.bytes,
                "ContentSequence" = p."ContentSequence" + 1,
                "LastMessagePurgeSequence" = p."ContentSequence" + 1
            FROM (SELECT "ProjectId", sum(bytes) AS bytes FROM removed GROUP BY "ProjectId") r
            WHERE p."Id" = r."ProjectId"
            """);

        migrationBuilder.CreateTable(
            name: "content_reports",
            columns: table => new
            {
                ReporterId = table.Column<Guid>(type: "uuid", nullable: false),
                Id = table.Column<Guid>(type: "uuid", nullable: false),
                CreatedAt = table.Column<DateTimeOffset>(type: "timestamp with time zone", nullable: false),
                Kind = table.Column<string>(type: "character varying(24)", maxLength: 24, nullable: false),
                Username = table.Column<string>(type: "character varying(64)", maxLength: 64, nullable: true),
                ProjectId = table.Column<Guid>(type: "uuid", nullable: true),
                ItemId = table.Column<Guid>(type: "uuid", nullable: true),
                AuthorId = table.Column<Guid>(type: "uuid", nullable: true),
                Note = table.Column<string>(type: "character varying(1000)", maxLength: 1000, nullable: false)
            },
            constraints: table =>
            {
                table.PrimaryKey("PK_content_reports", x => new { x.ReporterId, x.Id });
                table.ForeignKey(
                    name: "FK_content_reports_projects_ProjectId",
                    column: x => x.ProjectId,
                    principalTable: "projects",
                    principalColumn: "Id",
                    onDelete: ReferentialAction.Cascade);
                table.ForeignKey(
                    name: "FK_content_reports_users_AuthorId",
                    column: x => x.AuthorId,
                    principalTable: "users",
                    principalColumn: "Id",
                    onDelete: ReferentialAction.Cascade);
                table.ForeignKey(
                    name: "FK_content_reports_users_ReporterId",
                    column: x => x.ReporterId,
                    principalTable: "users",
                    principalColumn: "Id",
                    onDelete: ReferentialAction.Cascade);
            });

        migrationBuilder.CreateIndex(
            name: "IX_project_items_UserId_ProjectId",
            table: "project_items",
            columns: new[] { "UserId", "ProjectId" },
            filter: "\"Kind\" = 'message'");

        migrationBuilder.CreateIndex(
            name: "IX_content_reports_AuthorId",
            table: "content_reports",
            column: "AuthorId");

        migrationBuilder.CreateIndex(
            name: "IX_content_reports_CreatedAt",
            table: "content_reports",
            column: "CreatedAt");

        migrationBuilder.CreateIndex(
            name: "IX_content_reports_ProjectId",
            table: "content_reports",
            column: "ProjectId");
    }

    /// <inheritdoc />
    protected override void Down(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.DropTable(
            name: "content_reports");

        migrationBuilder.DropIndex(
            name: "IX_project_items_UserId_ProjectId",
            table: "project_items");

        migrationBuilder.DropColumn(
            name: "LastMessagePurgeSequence",
            table: "projects");
    }
}
