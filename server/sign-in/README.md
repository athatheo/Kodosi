# Sign-in pages, account page, and emails

This package builds the `kodosi` Keycloak theme using [Keycloakify](https://www.keycloakify.dev)
and React to match the native apps. It covers the sign-in flows, a single streamlined account page
replacing Keycloak's default account console, and transactional emails.

`extension/` is a Keycloak SPI extension that verifies email addresses using typed codes (during
registration, password reset, and unverified-email login) with zero links in the emails. It also
exposes Keycloak's server clock to the account page so DPoP proofs stay valid even when a user's
device clock is off.

## Deploying to Keycloak

Run the [sign-in checks](../../docs/DEVELOPMENT.md#commands) to produce the theme JAR in
`dist_keycloak/` and the extension JAR in `extension/target/`. Put both in Keycloak's `providers/`
directory. Set the realm's login, account and email themes to `kodosi`.

- In the registration flow, place `kodosi-mail-code` before the registration form, and place
  `kodosi-confirmed-email` inside the form right after user creation.
- In the reset credentials flow, replace the reset email step with `kodosi-mail-code`, placed
  after user selection.
- Enable the `kodosi-mail-code` required action, disable Keycloak's built-in Verify Email action,
  and keep the realm's "Verify email" setting on so password entry comes after code verification.
  Codes expire according to the realm's User-initiated action lifespan.
- Set `KODOSI_TERMS_URL` and `KODOSI_PRIVACY_URL` on Keycloak to show Terms and Privacy links.
- For account security notices, enable the realm's `email` event listener and pass
  `--spi-events-listener--email--include-events` with the events listed in `keycloak.sh`. The
  locked-account email invites users to reply, so send realm emails from a monitored inbox.
- With brute-force detection on, set Maximum Secondary Authentication Failures as configured in
  `keycloak.sh` so repeated bad 2FA codes permanently lock the account, and include
  `USER_DISABLED_BY_PERMANENT_LOCKOUT` in the included events list above so the lockout email
  fires.
- For CAPTCHA, the theme supports Keycloak's built-in reCAPTCHA as well as
  [keycloak-cloudflare-turnstile-provider](https://github.com/zymlabs/keycloak-cloudflare-turnstile-provider)
  and [keycloak-turnstile](https://github.com/panpaul/keycloak-turnstile). Allow
  `https://www.google.com` or `https://challenges.cloudflare.com` in the realm's `frame-src` CSP.
  In registration, place the CAPTCHA before `kodosi-mail-code` so emails aren't sent beforehand
  (`keycloak-cloudflare-turnstile-provider` handles this on its own step).

## Local development

Use [the pinned Bun](../../docs/DEVELOPMENT.md#toolchains), [Node.js](.node-version) and Docker.
From `server/sign-in`, run `bun ci`. Both `bun run theme` and `extension/maven.sh` use the
[project Maven wrapper](tools/maven/mvn). It verifies Maven, runs it in a pinned JDK container
and caches dependencies in the main checkout's `.tools/maven/`.

- `bun run dev` previews the pages with sample data at `http://localhost:3184`.
  Select a page with `?scene=<name>`, a contact sheet with `?sheet=0,12` or a language with
  `?lang=de`. Use Keycloak language tags, including `zh-CN` for Simplified Chinese. Sending a form
  opens the next page of `src/dev/gallery.tsx`.
- `./keycloak.sh` starts a disposable Keycloak and mailbox and prints their URLs.
  Use `./keycloak.sh code` for a CLI device login, `./keycloak.sh check pass|block|ask|refuse|off`
  for CAPTCHA responses and `./keycloak.sh down` to stop both services. For a second instance,
  set `KODOSI_SIGN_IN_RIG`, `KODOSI_SIGN_IN_KEYCLOAK_PORT` and `KODOSI_SIGN_IN_MAILBOX_PORT`.

## Implementation notes

- Preserve Keycloak's original form field `name` and `id` attributes. Keycloak's scripts and
  password managers rely on them.
- Keep account existence private in the UI and email-code flow. Show the same screens for
  existing addresses. Send those addresses an informational email instead of a verification code.
- Escape apostrophes by doubling them (`''`) in `src/email/messages/` (Java `MessageFormat` syntax).
- Write an email once, in `src/email/html/`. Its file in `src/email/text/` includes it and only
  changes the layout.
- Keycloak caches email images for 30 days, so give updated images a new filename.
- When upgrading Keycloak, update the version and image digest in `keycloak.sh` plus the versions
  in `extension/pom.xml` and `tools/keycloak-account-ui/package.json` (written `MMmmpp.0.0`), then
  re-verify the theme pages and email-code flow.
