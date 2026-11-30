using System.Globalization;
using System.Net;
using System.Net.Http.Headers;
using System.Security.Cryptography;
using System.Text.Json;
using Kodosi.Data;
using Kodosi.TerminalConnections;

namespace Kodosi.Push;

internal sealed class Apns(ApnsSettings settings, IHttpClientFactory http, TimeProvider clock) : IPushService
{
    internal static readonly TimeSpan TokenLife = TimeSpan.FromMinutes(50);
    private static readonly TimeSpan Expiry = TimeSpan.FromHours(1);
    private readonly Lock sync = new();
    private (string Value, DateTimeOffset Made)? token;

    public async Task<Delivery> SendAsync(PushToken device, PushNotice notice, CancellationToken ct)
    {
        var host = device.Environment == "production" ? "api.push.apple.com" : "api.sandbox.push.apple.com";
        using var request = new HttpRequestMessage(HttpMethod.Post, new Uri($"https://{host}/3/device/{device.Token}"))
        {
            Version = HttpVersion.Version20,
            VersionPolicy = HttpVersionPolicy.RequestVersionExact,
            Content = PushJson.Content(Payload(notice)),
        };
        request.Headers.Authorization = new AuthenticationHeaderValue("bearer", Token());
        request.Headers.Add("apns-topic", settings.Topic);
        if (notice.Alert is { } alert)
        {
            request.Headers.Add("apns-push-type", "alert");
            request.Headers.Add("apns-priority", alert.Status.State == "blocked" ? "10" : "5");
            request.Headers.Add("apns-collapse-id", alert.TerminalId.ToString());
            request.Headers.Add("apns-expiration", (clock.GetUtcNow() + Expiry).ToUnixTimeSeconds().ToString(CultureInfo.InvariantCulture));
        }
        else if (notice.Clears)
        {
            // Sending badge=0 as an alert push clears all of the app's notifications immediately, even
            // when the app is not running, which background pushes cannot guarantee.
            request.Headers.Add("apns-push-type", "alert");
            request.Headers.Add("apns-priority", "10");
            request.Headers.Add("apns-expiration", (clock.GetUtcNow() + Expiry).ToUnixTimeSeconds().ToString(CultureInfo.InvariantCulture));
        }
        else
        {
            request.Headers.Add("apns-push-type", "background");
            request.Headers.Add("apns-priority", "5");
            request.Headers.Add("apns-expiration", "0");
        }
        try
        {
            using var response = await http.CreateClient(nameof(Apns)).SendAsync(request, ct);
            if (response.IsSuccessStatusCode) return new(Delivered.Sent);
            var reason = await ReasonAsync(response, ct);
            var detail = $"{(int)response.StatusCode} {reason}";
            switch (response.StatusCode, reason)
            {
                case (HttpStatusCode.Gone, _) or (HttpStatusCode.BadRequest, "BadDeviceToken" or "DeviceTokenNotForTopic"):
                    return new(Delivered.Gone, detail);
                case (HttpStatusCode.Forbidden, "ExpiredProviderToken"):
                    lock (sync) token = null;
                    return new(Delivered.Retry, detail);
                case (HttpStatusCode.TooManyRequests or >= HttpStatusCode.InternalServerError, _):
                    return new(Delivered.Retry, detail);
                default:
                    return new(Delivered.Refused, detail);
            }
        }
        catch (Exception error) when (error is HttpRequestException or IOException || (error is TaskCanceledException && !ct.IsCancellationRequested))
        {
            return new(Delivered.Retry, error.GetType().Name);
        }
    }

    internal static byte[] Payload(PushNotice notice) => PushJson.Written(json =>
    {
        json.WriteStartObject();
        json.WriteStartObject("aps");
        if (notice.Alert is { } alert) Shown(json, alert);
        else if (notice.Clears) json.WriteNumber("badge", 0);
        else json.WriteNumber("content-available", 1);
        json.WriteEndObject();
        if (!notice.Clears) Listed(json, notice);
        json.WriteEndObject();
    });

    private static void Listed(Utf8JsonWriter json, PushNotice notice)
    {
        json.WriteStartObject("kodosi");
        if (notice.Alert is { } alert)
        {
            json.WriteString("terminal", alert.TerminalId);
            json.WriteString("agent", alert.Status.Program);
            json.WriteString("state", alert.Status.State);
            json.WriteString("kind", alert.Status.Kind);
        }
        json.WriteStartArray("pushed");
        foreach (var pushed in notice.Pushed) json.WriteStringValue(pushed.TerminalId);
        json.WriteEndArray();
        json.WriteEndObject();
    }

    private static void Shown(Utf8JsonWriter json, PushAlert alert)
    {
        var state = alert.Status.State;
        var (key, agent) = Alert(alert.Status);
        json.WriteStartObject("alert");
        json.WriteString("loc-key", key);
        if (agent is not null)
        {
            json.WriteStartArray("loc-args");
            json.WriteStringValue(agent);
            json.WriteEndArray();
        }
        json.WriteEndObject();
        if (alert.Sound) json.WriteString("sound", "default");
        json.WriteNumber("mutable-content", 1);
        json.WriteString("interruption-level", state == "blocked" ? "active" : "passive");
        json.WritePropertyName("relevance-score");
        json.WriteRawValue(state switch { "blocked" => "1.0", "error" => "0.6", _ => "0.3" });
        // Omit badge when zero; badge=0 makes iOS clear all of the app's notifications, including this one.
        if (alert.Waits > 0) json.WriteNumber("badge", alert.Waits);
    }

    private static (string Key, string? Agent) Alert(TerminalStatus status)
    {
        var agent = status.Program switch
        {
            "claude" => "Claude Code",
            "codex" => "Codex",
            "copilot" => "Copilot CLI",
            "cursor" => "Cursor",
            "opencode" => "OpenCode",
            "antigravity" => "Antigravity CLI",
            _ => null,
        };
        var sentence = (status.State, status.Kind) switch
        {
            ("blocked", "permission") => "asks for permission",
            ("blocked", "question") => "asks you a question",
            ("blocked", "auth") => "needs you to sign in",
            ("blocked", _) => "waits for you",
            ("done", _) => "finished",
            _ => "failed",
        };
        return (agent is null ? $"An agent {sentence}" : $"%@ {sentence}", agent);
    }

    private string Token()
    {
        lock (sync)
        {
            var now = clock.GetUtcNow();
            if (token is { } held && now - held.Made < TokenLife) return held.Value;
            var header = PushJson.Written(json =>
            {
                json.WriteStartObject();
                json.WriteString("alg", "ES256");
                json.WriteString("kid", settings.KeyId);
                json.WriteEndObject();
            });
            var claims = PushJson.Written(json =>
            {
                json.WriteStartObject();
                json.WriteString("iss", settings.TeamId);
                json.WriteNumber("iat", now.ToUnixTimeSeconds());
                json.WriteEndObject();
            });
            var value = PushJson.Signed(header, claims, bytes => settings.Key.SignData(bytes, HashAlgorithmName.SHA256));
            token = (value, now);
            return value;
        }
    }

    private static async Task<string> ReasonAsync(HttpResponseMessage response, CancellationToken ct)
    {
        try
        {
            using var json = JsonDocument.Parse(await response.Content.ReadAsByteArrayAsync(ct));
            return PushJson.Text(json.RootElement, "reason") ?? "";
        }
        catch (JsonException)
        {
            return "";
        }
    }
}
