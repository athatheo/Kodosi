using System;
using Microsoft.EntityFrameworkCore.Migrations;

#nullable disable

namespace Kodosi.Data.Migrations;

/// <inheritdoc />
public partial class _20261130090327_MarkUnread : Migration
{
    /// <inheritdoc />
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.CreateTable(
            name: "unread_conversations",
            columns: table => new
            {
                UserId = table.Column<Guid>(type: "uuid", nullable: false),
                ProjectId = table.Column<Guid>(type: "uuid", nullable: false)
            },
            constraints: table =>
            {
                table.PrimaryKey("PK_unread_conversations", x => new { x.ProjectId, x.UserId });
                table.ForeignKey(
                    name: "FK_unread_conversations_projects_ProjectId",
                    column: x => x.ProjectId,
                    principalTable: "projects",
                    principalColumn: "Id",
                    onDelete: ReferentialAction.Cascade);
                table.ForeignKey(
                    name: "FK_unread_conversations_users_UserId",
                    column: x => x.UserId,
                    principalTable: "users",
                    principalColumn: "Id",
                    onDelete: ReferentialAction.Cascade);
            });

        migrationBuilder.CreateTable(
            name: "unread_sessions",
            columns: table => new
            {
                UserId = table.Column<Guid>(type: "uuid", nullable: false),
                SessionId = table.Column<Guid>(type: "uuid", nullable: false)
            },
            constraints: table =>
            {
                table.PrimaryKey("PK_unread_sessions", x => new { x.UserId, x.SessionId });
                table.ForeignKey(
                    name: "FK_unread_sessions_sessions_SessionId",
                    column: x => x.SessionId,
                    principalTable: "sessions",
                    principalColumn: "Id",
                    onDelete: ReferentialAction.Cascade);
                table.ForeignKey(
                    name: "FK_unread_sessions_users_UserId",
                    column: x => x.UserId,
                    principalTable: "users",
                    principalColumn: "Id",
                    onDelete: ReferentialAction.Cascade);
            });

        migrationBuilder.CreateIndex(
            name: "IX_unread_conversations_UserId",
            table: "unread_conversations",
            column: "UserId");

        migrationBuilder.CreateIndex(
            name: "IX_unread_sessions_SessionId",
            table: "unread_sessions",
            column: "SessionId");
    }

    /// <inheritdoc />
    protected override void Down(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.DropTable(
            name: "unread_conversations");

        migrationBuilder.DropTable(
            name: "unread_sessions");
    }
}
