using Kodosi.Security;
using Xunit;

namespace Kodosi.HostTests;

public sealed class DeviceSessionTests
{
    [Fact]
    public void OnlyTheFirstAttemptCanConsumeAnUnexpiredChallengeForItsAccount()
    {
        var user = Guid.CreateVersion7();
        var other = Guid.CreateVersion7();
        foreach (var elapsed in new[] { 0, 119, 120, 121 })
        for (var pattern = 0; pattern < 16; pattern++)
        {
            var clock = new ManualClock();
            var sessions = new DeviceSessions(clock);
            var (id, bytes) = sessions.NewChallenge(user);
            clock.Advance(TimeSpan.FromSeconds(elapsed));
            for (var attempt = 0; attempt < 4; attempt++)
            {
                var who = (pattern & (1 << attempt)) == 0 ? user : other;
                if (attempt == 0 && who == user && elapsed < 120)
                    Assert.Equal(bytes, sessions.ConsumeChallenge(who, id));
                else
                    Assert.Equal(403, Assert.Throws<ApiException>(() => sessions.ConsumeChallenge(who, id)).Status);
            }
        }
    }

    [Fact]
    public void PendingChallengesAreBoundedPerAccount()
    {
        var sessions = new DeviceSessions(TimeProvider.System);
        var user = Guid.CreateVersion7();
        var other = Guid.CreateVersion7();
        for (var index = 0; index < 16; index++) sessions.NewChallenge(user);
        Assert.Equal(429, Assert.Throws<ApiException>(() => sessions.NewChallenge(user)).Status);
        sessions.NewChallenge(other);
    }

    [Fact]
    public void RevocationAffectsOnlyTheChosenAccountAndDevices()
    {
        var users = new[] { Guid.CreateVersion7(), Guid.CreateVersion7() };
        string[] devices = ["phone", "Phone", "mac"];
        foreach (var owner in users)
        foreach (var removed in devices.Append<string?>(null))
        {
            var sessions = new DeviceSessions(new ManualClock());
            var issued = (from user in users
                          from device in devices
                          select (user, device, secret: sessions.Open(user, device))).ToArray();
            sessions.Remove(owner, removed);
            sessions.Remove(owner, removed);
            foreach (var (user, device, secret) in issued)
            {
                var revoked = user == owner && (removed is null || device == removed);
                Assert.Equal(!revoked, sessions.Holds(user, device, secret));
                Assert.True(sessions.Holds(user, device, sessions.Open(user, device)));
                if (revoked) Assert.False(sessions.Holds(user, device, secret));
            }
        }
    }

    [Fact]
    public void ASessionHoldsForItsDeviceUntilItExpiresOrTheDeviceGoes()
    {
        var clock = new ManualClock();
        var sessions = new DeviceSessions(clock);
        var user = Guid.CreateVersion7();
        var first = sessions.Open(user, "phone");
        Assert.True(sessions.Holds(user, "phone", first));
        Assert.False(sessions.Holds(user, "mac", first));
        Assert.False(sessions.Holds(Guid.CreateVersion7(), "phone", first));
        for (var index = 0; index < first.Length; index++)
        {
            var changed = first.ToCharArray();
            changed[index] = changed[index] == 'A' ? 'B' : 'A';
            Assert.False(sessions.Holds(user, "phone", new string(changed)));
        }
        Assert.False(sessions.Holds(user, "phone", new string('A', 65)));
        Assert.False(sessions.Holds(user, "phone", null));

        var newer = Enumerable.Range(0, 4).Select(_ => sessions.Open(user, "phone")).ToArray();
        Assert.False(sessions.Holds(user, "phone", first));
        Assert.All(newer, secret => Assert.True(sessions.Holds(user, "phone", secret)));
        var mac = sessions.Open(user, "mac");
        sessions.Remove(user, "phone");
        Assert.All(newer, secret => Assert.False(sessions.Holds(user, "phone", secret)));
        Assert.True(sessions.Holds(user, "mac", mac));

        clock.Advance(TimeSpan.FromHours(12));
        Assert.False(sessions.Holds(user, "mac", mac));
        var fresh = sessions.Open(Guid.CreateVersion7(), "other");
        Assert.Equal(1, sessions.Count);
        Assert.NotEqual(fresh, mac);
    }
}
