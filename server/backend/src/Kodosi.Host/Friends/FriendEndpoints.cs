using Kodosi.Accounts;

namespace Kodosi.Friends;

internal static class FriendEndpoints
{
    public static void MapFriends(this IEndpointRouteBuilder app)
    {
        var group = app.MapGroup("/api/friends").RequireAuthorization();
        group.MapGet("/", async (DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            Results.Ok(await friends.ListAsync(caller.User.Id, ct)));
        group.MapGet("/requests", async (DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            Results.Ok(await friends.RequestsAsync(caller.User.Id, ct)));
        group.MapPost("/requests", async (FriendRequest body, DeviceCaller caller, FriendService friends, CancellationToken ct) =>
        {
            if (body.Check) return Results.Ok(await friends.CheckRequestAsync(caller.User.Id, body.Username, body.UserId, ct));
            await friends.MutateAsync(caller.User.Id, body.Username, body.UserId, "send", ct);
            return Results.NoContent();
        });
        foreach (var action in new[] { "accept", "reject", "cancel" })
            group.MapPost($"/requests/{{username}}/{action}", (string username, DeviceCaller caller, FriendService friends, CancellationToken ct) =>
                friends.MutateAsync(caller.User.Id, username, action, ct));
        group.MapDelete("/{username}", (string username, DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            friends.MutateAsync(caller.User.Id, username, "remove", ct));
        group.MapGet("/blocked", async (DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            Results.Ok(await friends.BlockedAsync(caller.User.Id, ct)));
        group.MapPut("/blocked/{username}", (string username, DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            friends.MutateAsync(caller.User.Id, username, "block", ct));
        group.MapDelete("/blocked/{username}", (string username, DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            friends.MutateAsync(caller.User.Id, username, "unblock", ct));
        var list = app.MapGroup("/api/me/friend-list").RequireAuthorization();
        list.MapGet("/", async (long? after, DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            Results.Ok(await friends.SignedListAsync(caller.User.Id, after, ct)));
        list.MapPut("/", (FriendService.SignedFriendList body, DeviceCaller caller, FriendService friends, CancellationToken ct) =>
            friends.ReplaceSignedListAsync(caller.User.Id, body, ct));
    }

    private sealed record FriendRequest(string? Username = null, Guid? UserId = null, bool Check = false);
}
