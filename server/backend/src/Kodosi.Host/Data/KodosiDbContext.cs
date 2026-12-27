using Microsoft.EntityFrameworkCore;

namespace Kodosi.Data;

public sealed class KodosiDbContext(DbContextOptions<KodosiDbContext> options) : DbContext(options)
{
    public DbSet<ContentReport> Reports => Set<ContentReport>();
    public DbSet<User> Users => Set<User>();
    public DbSet<DeletedAccount> DeletedAccounts => Set<DeletedAccount>();
    public DbSet<Device> Devices => Set<Device>();
    public DbSet<PushToken> PushTokens => Set<PushToken>();
    public DbSet<DeviceList> DeviceLists => Set<DeviceList>();
    public DbSet<DeviceLink> DeviceLinks => Set<DeviceLink>();
    public DbSet<IdentityReset> IdentityResets => Set<IdentityReset>();
    public DbSet<Friendship> Friendships => Set<Friendship>();
    public DbSet<Block> Blocks => Set<Block>();
    public DbSet<FriendList> FriendLists => Set<FriendList>();
    public DbSet<Session> Sessions => Set<Session>();
    public DbSet<TerminalPush> TerminalPushes => Set<TerminalPush>();
    public DbSet<SessionMember> SessionMembers => Set<SessionMember>();
    public DbSet<HiddenSession> HiddenSessions => Set<HiddenSession>();
    public DbSet<UnreadSession> UnreadSessions => Set<UnreadSession>();
    public DbSet<Project> Projects => Set<Project>();
    public DbSet<ProjectMember> ProjectMembers => Set<ProjectMember>();
    public DbSet<ProjectInvitation> ProjectInvitations => Set<ProjectInvitation>();
    public DbSet<ClearedConversation> ClearedConversations => Set<ClearedConversation>();
    public DbSet<UnreadConversation> UnreadConversations => Set<UnreadConversation>();

    public DbSet<ProjectRecipientKey> ProjectRecipientKeys => Set<ProjectRecipientKey>();
    public DbSet<ProjectKeyState> ProjectKeyStates => Set<ProjectKeyState>();
    public DbSet<ProjectItem> ProjectItems => Set<ProjectItem>();

    public Task<User> LockUserAsync(Guid id, CancellationToken ct) =>
        Users.FromSql($"SELECT * FROM users WHERE \"Id\" = {id} FOR UPDATE").SingleAsync(ct);

    protected override void OnModelCreating(ModelBuilder model)
    {
        model.Entity<User>(e =>
        {
            e.ToTable("users");
            e.HasKey(x => x.Id);
            e.Property(x => x.Issuer).HasMaxLength(512);
            e.Property(x => x.Subject).HasMaxLength(512);
            e.Property(x => x.Handle).HasMaxLength(64);
            e.Property(x => x.DisplayName).HasMaxLength(128);
            e.Property(x => x.Plan).HasMaxLength(64);
            e.HasIndex(x => new { x.Issuer, x.Subject }).IsUnique();
            e.HasIndex(x => x.Handle).IsUnique();
        });
        model.Entity<ContentReport>(e =>
        {
            e.ToTable("content_reports");
            e.HasKey(x => new { x.ReporterId, x.Id });
            e.Property(x => x.Kind).HasMaxLength(24);
            e.Property(x => x.Username).HasMaxLength(64);
            e.Property(x => x.Note).HasMaxLength(ContentReport.MaximumNoteBytes);
            e.HasIndex(x => x.CreatedAt);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.ReporterId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.AuthorId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<DeletedAccount>(e =>
        {
            e.ToTable("deleted_accounts"); e.HasKey(x => new { x.Issuer, x.Subject });
            e.Property(x => x.Issuer).HasMaxLength(512);
            e.Property(x => x.Subject).HasMaxLength(512);
            e.HasIndex(x => x.DeletedAt);
        });
        model.Entity<Device>(e =>
        {
            e.ToTable("devices"); e.HasKey(x => x.Id);
            e.Property(x => x.Id).HasMaxLength(256);
            e.Property(x => x.SignerDeviceId).HasMaxLength(256);
            e.HasIndex(x => x.UserId);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Restrict);
        });
        model.Entity<PushToken>(e =>
        {
            e.ToTable("push_tokens"); e.HasKey(x => x.DeviceId);
            e.Property(x => x.DeviceId).HasMaxLength(256);
            e.Property(x => x.Platform).HasMaxLength(8);
            e.Property(x => x.Token).HasMaxLength(4096);
            e.Property(x => x.Environment).HasMaxLength(16);
            e.HasIndex(x => x.UserId);
            e.HasIndex(x => x.Token).HasMethod("hash");
            e.HasOne<Device>().WithOne().HasForeignKey<PushToken>(x => x.DeviceId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<DeviceList>(e =>
        {
            e.ToTable("device_lists"); e.HasKey(x => x.UserId);
            e.Property(x => x.Generation).IsConcurrencyToken();
            e.HasOne<User>().WithOne().HasForeignKey<DeviceList>(x => x.UserId).OnDelete(DeleteBehavior.Restrict);
        });
        model.Entity<DeviceLink>(e =>
        {
            e.ToTable("device_links"); e.HasKey(x => x.Id);
            e.Property(x => x.DeviceCodeHash).HasMaxLength(64);
            e.Property(x => x.DeviceId).HasMaxLength(256);
            e.Property(x => x.Label).HasMaxLength(128);
            e.Property(x => x.State).HasMaxLength(16);
            e.HasIndex(x => x.DeviceCodeHash).IsUnique();
            e.HasIndex(x => x.ExpiresAt);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<IdentityReset>(e =>
        {
            e.ToTable("identity_resets"); e.HasKey(x => x.UserId);
            e.Property(x => x.DeviceId).HasMaxLength(256);
            e.Property(x => x.DeviceLabel).HasMaxLength(128);
            e.HasOne<User>().WithOne().HasForeignKey<IdentityReset>(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<Friendship>(e =>
        {
            e.ToTable("friendships"); e.HasKey(x => new { x.FirstUserId, x.SecondUserId });
            e.HasOne<User>().WithMany().HasForeignKey(x => x.FirstUserId).OnDelete(DeleteBehavior.Restrict);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.SecondUserId).OnDelete(DeleteBehavior.Restrict);
        });
        model.Entity<Block>(e =>
        {
            e.ToTable("blocks"); e.HasKey(x => new { x.BlockerId, x.BlockedId });
            e.HasIndex(x => x.BlockedId);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.BlockerId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.BlockedId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<FriendList>(e =>
        {
            e.ToTable("friend_lists"); e.HasKey(x => new { x.UserId, x.Revision });
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<Session>(e =>
        {
            e.ToTable("sessions"); e.HasKey(x => x.Id);
            e.Property(x => x.HostDeviceId).HasMaxLength(256);
            e.Property(x => x.HostName).HasMaxLength(128);
            e.Property(x => x.Name).HasMaxLength(128);
            e.Property(x => x.ProjectDeviceId).HasMaxLength(256);
            e.Property(x => x.ProjectHistory).HasMaxLength(64);
            e.Property(x => x.CloseDeviceId).HasMaxLength(256);
            e.Property(x => x.AuthorizationRevision).IsConcurrencyToken();
            e.HasIndex(x => x.IncarnationId).IsUnique();
            e.HasIndex(x => new { x.Ended, x.ExpiresAt });
            e.HasIndex(x => new { x.OwnerUserId, x.Ended });
            e.HasOne<User>().WithMany().HasForeignKey(x => x.OwnerUserId).OnDelete(DeleteBehavior.Restrict);
            e.HasOne<Device>().WithMany().HasForeignKey(x => x.HostDeviceId).OnDelete(DeleteBehavior.Restrict);
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.SetNull);
        });
        model.Entity<TerminalPush>(e =>
        {
            e.ToTable("terminal_pushes"); e.HasKey(x => x.SessionId);
            e.Property(x => x.Program).HasMaxLength(32);
            e.Property(x => x.State).HasMaxLength(16);
            e.Property(x => x.Kind).HasMaxLength(16);
            e.HasOne<Session>().WithOne().HasForeignKey<TerminalPush>(x => x.SessionId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<SessionMember>(e =>
        {
            e.ToTable("session_members"); e.HasKey(x => new { x.SessionId, x.UserId });
            e.HasOne<Session>().WithMany().HasForeignKey(x => x.SessionId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Restrict);
        });
        model.Entity<HiddenSession>(e =>
        {
            e.ToTable("hidden_sessions"); e.HasKey(x => new { x.UserId, x.SessionId });
            e.HasIndex(x => x.SessionId);
            e.HasOne<Session>().WithMany().HasForeignKey(x => x.SessionId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<UnreadSession>(e =>
        {
            e.ToTable("unread_sessions"); e.HasKey(x => new { x.UserId, x.SessionId });
            e.HasIndex(x => x.SessionId);
            e.HasOne<Session>().WithMany().HasForeignKey(x => x.SessionId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<Project>(e =>
        {
            e.ToTable("projects"); e.HasKey(x => x.Id);
            e.Property(x => x.Name).HasMaxLength(128);
            e.HasIndex(x => new { x.Dosi, x.OwnerUserId }).IsUnique().HasFilter("\"Dosi\"");
            e.HasIndex(x => new { x.Notes, x.OwnerUserId }).IsUnique().HasFilter("\"Notes\"");
            e.HasIndex(x => new { x.Speech, x.OwnerUserId }).IsUnique().HasFilter("\"Speech\"");
            e.HasOne<User>().WithMany().HasForeignKey(x => x.OwnerUserId).OnDelete(DeleteBehavior.Restrict);
        });
        model.Entity<ProjectMember>(e =>
        {
            e.ToTable("project_members"); e.HasKey(x => new { x.ProjectId, x.UserId });
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Restrict);
        });
        model.Entity<ClearedConversation>(e =>
        {
            e.ToTable("cleared_conversations"); e.HasKey(x => new { x.ProjectId, x.UserId });
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<UnreadConversation>(e =>
        {
            e.ToTable("unread_conversations"); e.HasKey(x => new { x.ProjectId, x.UserId });
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<ProjectRecipientKey>(e =>
        {
            e.ToTable("project_recipient_keys"); e.HasKey(x => x.DeviceId);
            e.Property(x => x.DeviceId).HasMaxLength(256);
            e.HasOne<Device>().WithOne().HasForeignKey<ProjectRecipientKey>(x => x.DeviceId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<ProjectKeyState>(e =>
        {
            e.ToTable("project_key_states"); e.HasKey(x => new { x.ProjectId, x.Version });
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<ProjectItem>(e =>
        {
            e.ToTable("project_items"); e.HasKey(x => new { x.ProjectId, x.Id });
            e.Property(x => x.Kind).HasMaxLength(16);
            e.Property(x => x.DeviceId).HasMaxLength(256);
            e.Property(x => x.Version).IsConcurrencyToken();
            e.HasIndex(x => new { x.UserId, x.ProjectId }).HasFilter("\"Kind\" = 'message'");
            e.HasIndex(x => new { x.ProjectId, x.Sequence }).IsUnique();
            e.HasIndex(x => new { x.ProjectId, x.Kind, x.Sequence });
            e.HasIndex(x => new { x.ProjectId, x.Kind, x.Position });
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.Cascade);
        });
        model.Entity<ProjectInvitation>(e =>
        {
            e.ToTable("project_invitations"); e.HasKey(x => x.Id);
            e.HasIndex(x => new { x.ProjectId, x.UserId }).IsUnique();
            e.HasOne<Project>().WithMany().HasForeignKey(x => x.ProjectId).OnDelete(DeleteBehavior.Cascade);
            e.HasOne<User>().WithMany().HasForeignKey(x => x.UserId).OnDelete(DeleteBehavior.Restrict);
        });
    }
}
