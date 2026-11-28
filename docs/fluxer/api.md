# The documented API
Fluxer's documentation describes 576 operations across 74 documents. This is
that inventory: one line per operation, grouped by the document it appears in.
Each line is `METHOD path`, and nothing else.

`crates/yapfast-fluxer/tests/coverage.rs` reads this file and compares it with
`api::catalog::all()` in both directions, so an operation cannot be dropped,
invented, or quietly re-pointed at another base. Editing this file without
changing the catalog, or the reverse, fails that test.

Operations are listed with the base they hang off: `/v1` for the API the
window uses, `/media` and the static hosts for pictures, and `relay` for
uploads.

### [admin-api/api-keys.mdx]
- `GET /v1/admin/api-keys`
- `POST /v1/admin/api-keys`
- `GET /v1/admin/api-keys/{key_id}`
- `PATCH /v1/admin/api-keys/{key_id}`
- `DELETE /v1/admin/api-keys/{key_id}`
### [admin-api/applications.mdx]
- `GET /v1/admin/applications`
- `GET /v1/admin/applications/{application_id}`
- `PATCH /v1/admin/applications/{application_id}`
### [admin-api/archives.mdx]
- `GET /v1/admin/archives`
- `GET /v1/admin/archives/{subject_type}/{subject_id}/{archive_id}`
- `GET /v1/admin/archives/{subject_type}/{subject_id}/{archive_id}/download`
- `GET /v1/signed-downloads/{filename}`
### [admin-api/badges.mdx]
- `GET /v1/admin/badges`
- `POST /v1/admin/badges`
- `PATCH /v1/admin/badges/{badge_id}`
- `DELETE /v1/admin/badges/{badge_id}`
- `PATCH /v1/admin/badges/order`
- `PUT /v1/admin/badges/order`
- `PATCH /v1/admin/badges/settings`
- `PUT /v1/admin/badges/built-in/{kind}`
- `DELETE /v1/admin/badges/built-in/{kind}`
- `PUT /v1/admin/badges/built-in/{kind}/hidden`
- `DELETE /v1/admin/badges/built-in/{kind}/hidden`
### [admin-api/blocklists.mdx]
- `GET /v1/admin/blocklists`
- `GET /v1/admin/blocklists/{list_type}/entries`
- `POST /v1/admin/blocklists/{list_type}/entries`
- `PUT /v1/admin/blocklists/{list_type}/entries`
- `DELETE /v1/admin/blocklists/{list_type}/entries`
- `GET /v1/admin/blocklists/{list_type}/entries/{entry_value}`
- `PATCH /v1/admin/blocklists/{list_type}/entries/{entry_value}`
- `DELETE /v1/admin/blocklists/{list_type}/entries/{entry_value}`
- `POST /v1/admin/users/{user_id}/avatar-block`
### [admin-api/bulk-jobs.mdx]
- `POST /v1/admin/bulk-jobs`
### [admin-api/discovery.mdx]
- `GET /v1/admin/discovery/applications`
- `PATCH /v1/admin/discovery/applications/{guild_id}`
- `GET /v1/admin/discovery/categories`
- `GET /v1/admin/discovery/categories/{category_id}/listings`
- `GET /v1/admin/discovery/listings`
- `PATCH /v1/admin/discovery/listings`
- `PATCH /v1/admin/discovery/listings/{guild_id}`
- `DELETE /v1/admin/discovery/listings/{guild_id}`
### [admin-api/enforcement.mdx]
- `GET /v1/admin/enforcement-decisions`
- `GET /v1/admin/enforcement-decisions/{decision_id}`
- `POST /v1/admin/enforcement-decisions/{decision_id}/notes`
- `POST /v1/admin/enforcement-decisions/{decision_id}/end`
- `POST /v1/admin/enforcement-decisions/{decision_id}/supersede`
### [admin-api/gateway.mdx]
- `GET /v1/admin/gateway/stats`
- `GET /v1/admin/gateway/memory-stats`
- `GET /v1/admin/gateway/voice-state-counts`
- `POST /v1/admin/gateway/reloads`
### [admin-api/gift-codes.mdx]
- `POST /v1/admin/gift-codes`
- `DELETE /v1/admin/gift-codes/{code}`
### [admin-api/guilds.mdx]
- `GET /v1/admin/guilds`
- `GET /v1/admin/guilds/{guild_id}`
- `PATCH /v1/admin/guilds/{guild_id}`
- `DELETE /v1/admin/guilds/{guild_id}`
- `GET /v1/admin/guilds/{guild_id}/members`
- `PUT /v1/admin/guilds/{guild_id}/members/{user_id}`
- `DELETE /v1/admin/guilds/{guild_id}/members/{user_id}`
- `PUT /v1/admin/guilds/{guild_id}/bans/{user_id}`
- `DELETE /v1/admin/guilds/{guild_id}/bans/{user_id}`
- `DELETE /v1/admin/guilds/{guild_id}/roles/{role_id}/icon`
- `GET /v1/admin/guilds/{guild_id}/emojis`
- `GET /v1/admin/guilds/{guild_id}/stickers`
- `DELETE /v1/admin/guilds/{guild_id}/assets`
- `GET /v1/admin/guilds/{guild_id}/audit-logs`
- `POST /v1/admin/guilds/{guild_id}/reloads`
- `POST /v1/admin/guilds/{guild_id}/shutdowns`
- `POST /v1/admin/guilds/{guild_id}/archives`
### [admin-api/index.mdx]
- `GET /v1/admin/acls`
- `GET /v1/admin/audit-logs`
- `GET /v1/admin/audit-logs/{log_id}`
### [admin-api/instance.mdx]
- `GET /v1/admin/instance/config`
- `PATCH /v1/admin/instance/config`
- `POST /v1/admin/instance/config/branding-assets`
- `POST /v1/admin/instance/config/smtp-tests`
- `POST /v1/admin/instance/registration-urls`
- `DELETE /v1/admin/instance/registration-urls/{registration_url_id}`
- `PATCH /v1/admin/instance/registration-urls/{registration_url_id}`
- `GET /v1/admin/instance/pending-registrations`
- `PATCH /v1/admin/instance/pending-registrations/{user_id}`
- `GET /v1/admin/limit-config`
- `PUT /v1/admin/limit-config`
### [admin-api/jobs.mdx]
- `GET /v1/admin/jobs`
- `GET /v1/admin/jobs/active`
- `GET /v1/admin/jobs/{job_id}`
- `PUT /v1/admin/jobs/{job_id}/cancellation`
### [admin-api/messages.mdx]
- `GET /v1/admin/channels/{channel_id}/messages`
- `GET /v1/admin/channels/{channel_id}/messages/{message_id}`
- `DELETE /v1/admin/channels/{channel_id}/messages/{message_id}`
- `GET /v1/admin/messages`
- `GET /v1/admin/messages/shreds/{job_id}`
### [admin-api/reports.mdx]
- `GET /v1/admin/reports`
- `GET /v1/admin/report-reasons`
- `GET /v1/admin/reports/{report_id}`
- `PATCH /v1/admin/reports/{report_id}`
- `GET /v1/admin/reports/{report_id}/notes`
- `POST /v1/admin/reports/{report_id}/notes`
- `POST /v1/admin/reports/{report_id}/legal-hold`
- `DELETE /v1/admin/reports/{report_id}`
### [admin-api/search-indexes.mdx]
- `POST /v1/admin/search/indexes/{index_name}/refreshes`
- `GET /v1/admin/search/index-refreshes/{job_id}`
### [admin-api/system-dms.mdx]
- `POST /v1/admin/system-dms`
### [admin-api/threads.mdx]
- `GET /v1/admin/guilds/{guild_id}/threads`
- `DELETE /v1/admin/channels/{channel_id}`
### [admin-api/users.mdx]
- `GET /v1/admin/users`
- `GET /v1/admin/users/@me`
- `GET /v1/admin/users/{user_id}`
- `POST /v1/admin/users`
- `PATCH /v1/admin/users/{user_id}/username`
- `PATCH /v1/admin/users/{user_id}/email`
- `PUT /v1/admin/users/{user_id}/email-verification`
- `POST /v1/admin/users/{user_id}/verification-email`
- `POST /v1/admin/users/{user_id}/password-reset`
- `POST /v1/admin/users/{user_id}/password-reset-link`
- `POST /v1/admin/users/{user_id}/sign-in-link`
- `POST /v1/admin/sso/sign-in`
- `DELETE /v1/admin/users/{user_id}/recovery-kit`
- `PATCH /v1/admin/users/{user_id}/date-of-birth`
- `DELETE /v1/admin/users/{user_id}/profile-fields`
- `PUT /v1/admin/users/{user_id}/bot-status`
- `PUT /v1/admin/users/{user_id}/system-status`
- `PUT /v1/admin/users/{user_id}/acls`
- `PUT /v1/admin/users/{user_id}/traits`
- `PATCH /v1/admin/users/{user_id}/badges`
- `PATCH /v1/admin/users/{user_id}/flags`
- `PATCH /v1/admin/users/{user_id}/premium-flags`
- `DELETE /v1/admin/users/{user_id}/premium`
- `PUT /v1/admin/users/{user_id}/ban`
- `GET /v1/admin/users/{user_id}/network-block-candidates`
- `DELETE /v1/admin/users/{user_id}/ban`
- `POST /v1/admin/users/{user_id}/warnings`
- `PUT /v1/admin/users/{user_id}/feature-limits`
- `PUT /v1/admin/users/{user_id}/deletion`
- `DELETE /v1/admin/users/{user_id}/deletion`
- `GET /v1/admin/users/{user_id}/guilds`
- `GET /v1/admin/users/{user_id}/sso-identities`
- `GET /v1/admin/sso-identities`
- `PUT /v1/admin/users/{user_id}/sso-identities`
- `DELETE /v1/admin/users/{user_id}/sso-identities`
- `POST /v1/admin/sso-identities/migrate`
- `GET /v1/admin/users/{user_id}/dm-channels`
- `GET /v1/admin/users/{user_id}/applications`
- `GET /v1/admin/users/{user_id}/relationships`
- `DELETE /v1/admin/users/{user_id}/relationships`
- `DELETE /v1/admin/users/{user_id}/relationships/{target_user_id}`
- `GET /v1/admin/users/{user_id}/sessions`
- `GET /v1/admin/app-sessions`
- `DELETE /v1/admin/users/{user_id}/sessions`
- `GET /v1/admin/users/{user_id}/webauthn-credentials`
- `DELETE /v1/admin/users/{user_id}/webauthn-credentials/{credential_id}`
- `DELETE /v1/admin/users/{user_id}/mfa`
- `DELETE /v1/admin/users/{user_id}/messages`
- `POST /v1/admin/users/{user_id}/message-shreds/preview`
- `POST /v1/admin/users/{user_id}/message-shreds`
- `DELETE /v1/admin/users/{user_id}/message-deletion`
- `POST /v1/admin/users/{user_id}/archives`
- `GET /v1/admin/users/{user_id}/change-log`
### [admin-api/voice.mdx]
- `GET /v1/admin/voice/regions`
- `GET /v1/admin/voice/regions/{region_id}`
- `POST /v1/admin/voice/regions`
- `PATCH /v1/admin/voice/regions/{region_id}`
- `DELETE /v1/admin/voice/regions/{region_id}`
- `GET /v1/admin/voice/regions/{region_id}/servers`
- `GET /v1/admin/voice/regions/{region_id}/servers/{server_id}`
- `POST /v1/admin/voice/regions/{region_id}/servers`
- `PATCH /v1/admin/voice/regions/{region_id}/servers/{server_id}`
- `DELETE /v1/admin/voice/regions/{region_id}/servers/{server_id}`
- `POST /v1/admin/voice/regions/{region_id}/servers/{server_id}/test-token`
- `POST /v1/admin/voice/join-tokens`
- `GET /v1/admin/voice/join-tokens`
- `DELETE /v1/admin/voice/join-tokens/{token_id}`
- `POST /v1/voice/join/preview`
- `POST /v1/voice/join`
- `GET /v1/voice/node`
- `PATCH /v1/voice/node`
- `DELETE /v1/voice/node`
### [http-api/applications.mdx]
- `GET /v1/users/@me/applications`
- `GET /v1/oauth2/applications/@me`
- `GET /v1/applications/@me`
- `GET /v1/oauth2/applications/{id}/public`
- `POST /v1/oauth2/applications`
- `GET /v1/oauth2/applications/{id}`
- `PATCH /v1/oauth2/applications/{id}`
- `PATCH /v1/oauth2/applications/{id}/bot`
- `POST /v1/oauth2/applications/{id}/bot/reset-token`
- `POST /v1/oauth2/applications/{id}/client-secret/reset`
- `DELETE /v1/oauth2/applications/{id}`
### [http-api/authentication.mdx]
- `GET /v1/auth/sso/status`
- `POST /v1/auth/sso/start`
- `POST /v1/auth/sso/complete`
- `POST /v1/users/@me/sso/link/start`
- `DELETE /v1/users/@me/sso`
- `POST /v1/auth/register`
- `POST /v1/auth/identify`
- `POST /v1/auth/email-code/send`
- `POST /v1/auth/email-code/verify`
- `GET /v1/auth/register/handoff/challenge`
- `POST /v1/auth/register/handoff`
- `POST /v1/auth/register/handoff/redeem`
- `POST /v1/auth/login`
- `POST /v1/auth/login/mfa/totp`
- `POST /v1/auth/login/mfa/webauthn/authentication-options`
- `POST /v1/auth/login/mfa/webauthn`
- `POST /v1/auth/webauthn/authentication-options`
- `POST /v1/auth/webauthn/authenticate`
- `POST /v1/auth/logout`
- `POST /v1/auth/verify`
- `POST /v1/auth/verify/resend`
- `POST /v1/auth/forgot`
- `GET /v1/auth/reset/{token}`
- `POST /v1/auth/reset`
- `POST /v1/auth/recover`
- `POST /v1/auth/email-revert`
- `GET /v1/auth/sessions`
- `POST /v1/auth/sessions/logout`
- `POST /v1/auth/authorize-ip`
- `POST /v1/auth/sign-in-link`
- `POST /v1/auth/ip-authorization/resend`
- `GET /v1/auth/ip-authorization/poll`
- `POST /v1/auth/username-suggestions`
- `GET /v1/auth/username-availability`
- `POST /v1/auth/handoff/initiate`
- `GET /v1/auth/handoff/{code}/info`
- `POST /v1/auth/handoff/complete`
- `POST /v1/auth/handoff/{code}/deny`
- `GET /v1/auth/handoff/{code}/status`
- `POST /v1/auth/handoff/{code}/status`
- `DELETE /v1/auth/handoff/{code}`
- `POST /v1/auth/origin-handoff`
- `POST /v1/auth/origin-handoff/redeem`
### [http-api/billing.mdx]
- `POST /v1/stripe/checkout/subscription`
- `POST /v1/stripe/checkout/gift`
- `POST /v1/stripe/webhook`
### [http-api/calls.mdx]
- `GET /v1/channels/{channel_id}/call`
- `PATCH /v1/channels/{channel_id}/call`
- `POST /v1/channels/{channel_id}/call/ring`
- `POST /v1/channels/{channel_id}/call/stop-ringing`
- `POST /v1/channels/{channel_id}/call/end`
### [http-api/channels.mdx]
- `GET /v1/channels/{channel_id}`
- `GET /v1/channels/{channel_id}/slowmode`
- `GET /v1/channels/{channel_id}/rtc-regions`
- `PATCH /v1/channels/{channel_id}`
- `DELETE /v1/channels/{channel_id}`
- `PUT /v1/channels/{channel_id}/recipients/{user_id}`
- `DELETE /v1/channels/{channel_id}/recipients/{user_id}`
- `PUT /v1/channels/{channel_id}/permissions/{overwrite_id}`
- `DELETE /v1/channels/{channel_id}/permissions/{overwrite_id}`
- `POST /v1/channels/{channel_id}/followers`
- `GET /v1/channels/{channel_id}/follower-stats`
### [http-api/connections.mdx]
- `GET /v1/users/@me/connections`
- `POST /v1/users/@me/connections`
- `POST /v1/users/@me/connections/verify`
- `PATCH /v1/users/@me/connections/{type}/{connection_id}`
- `DELETE /v1/users/@me/connections/{type}/{connection_id}`
- `PATCH /v1/users/@me/connections/reorder`
- `POST /v1/users/@me/connections/bluesky/authorize`
- `POST /v1/users/@me/connections/oauth/{provider_id}/authorize`
- `GET /connections/bluesky/client-metadata.json`
- `GET /connections/bluesky/jwks.json`
### [http-api/discovery.mdx]
- `GET /v1/discovery/guilds`
- `GET /v1/discovery/categories`
- `GET /v1/discovery/guilds/{guild_id}/channels/{channel_id}`
- `POST /v1/discovery/guilds/{guild_id}/visit`
- `POST /v1/discovery/guilds/{guild_id}/join`
- `POST /v1/guilds/{guild_id}/discovery`
- `PATCH /v1/guilds/{guild_id}/discovery`
- `DELETE /v1/guilds/{guild_id}/discovery`
- `GET /v1/guilds/{guild_id}/discovery`
### [http-api/entrance-sounds.mdx]
- `GET /v1/users/@me/entrance-sounds`
- `POST /v1/users/@me/entrance-sounds`
- `PATCH /v1/users/@me/entrance-sounds/{sound_id}`
- `DELETE /v1/users/@me/entrance-sounds/{sound_id}`
- `PUT /v1/users/@me/entrance-sound-selections`
- `POST /v1/voice/channels/{channel_id}/entrance-sound`
### [http-api/experiments.mdx]
- `GET /v1/experiments`
### [http-api/expressions.mdx]
- `GET /v1/emojis/{emoji_id}/metadata`
- `GET /v1/stickers/{sticker_id}/metadata`
- `GET /v1/emojis/{emoji_id}/source`
- `GET /v1/stickers/{sticker_id}/source`
### [http-api/forums.mdx]
- `POST /v1/channels/{channel_id}/tags`
- `PUT /v1/channels/{channel_id}/tags/{tag_id}`
- `DELETE /v1/channels/{channel_id}/tags/{tag_id}`
- `POST /v1/channels/{channel_id}/post-data`
### [http-api/gateway.mdx]
- `GET /v1/gateway/bot`
### [http-api/gifs.mdx]
- `GET /v1/gifs/search`
- `GET /v1/gifs/featured`
- `GET /v1/gifs/trending`
- `GET /v1/gifs/suggest`
- `POST /v1/gifs/register-share`
### [http-api/gifts.mdx]
- `GET /v1/gifts/{code}`
- `POST /v1/gifts/{code}/redeem`
### [http-api/guild-audit-logs.mdx]
- `GET /v1/guilds/{guild_id}/audit-logs`
### [http-api/guild-channels.mdx]
- `GET /v1/guilds/{guild_id}/channels`
- `POST /v1/guilds/{guild_id}/channels`
- `PATCH /v1/guilds/{guild_id}/channels`
### [http-api/guild-emojis.mdx]
- `GET /v1/guilds/{guild_id}/emojis`
- `POST /v1/guilds/{guild_id}/emojis`
- `POST /v1/guilds/{guild_id}/emojis/bulk`
- `POST /v1/guilds/{guild_id}/emojis/clone`
- `PATCH /v1/guilds/{guild_id}/emojis/{emoji_id}`
- `DELETE /v1/guilds/{guild_id}/emojis/{emoji_id}`
### [http-api/guild-member-search.mdx]
- `POST /v1/guilds/{guild_id}/members-search`
### [http-api/guild-members.mdx]
- `GET /v1/guilds/{guild_id}/members`
- `GET /v1/guilds/{guild_id}/members/@me`
- `GET /v1/guilds/{guild_id}/members/{user_id}`
- `PATCH /v1/guilds/{guild_id}/members/@me`
- `PATCH /v1/guilds/{guild_id}/members/{user_id}`
- `DELETE /v1/guilds/{guild_id}/members/{user_id}`
- `POST /v1/guilds/{guild_id}/transfer-ownership`
- `PUT /v1/guilds/{guild_id}/members/{user_id}/roles/{role_id}`
- `DELETE /v1/guilds/{guild_id}/members/{user_id}/roles/{role_id}`
### [http-api/guild-moderation.mdx]
- `GET /v1/guilds/{guild_id}/bans`
- `GET /v1/guilds/{guild_id}/bans/{user_id}`
- `PUT /v1/guilds/{guild_id}/bans/{user_id}`
- `DELETE /v1/guilds/{guild_id}/bans/{user_id}`
### [http-api/guild-stickers.mdx]
- `GET /v1/guilds/{guild_id}/stickers`
- `POST /v1/guilds/{guild_id}/stickers`
- `POST /v1/guilds/{guild_id}/stickers/bulk`
- `POST /v1/guilds/{guild_id}/stickers/clone`
- `PATCH /v1/guilds/{guild_id}/stickers/{sticker_id}`
- `DELETE /v1/guilds/{guild_id}/stickers/{sticker_id}`
### [http-api/guilds.mdx]
- `POST /v1/guilds`
- `GET /v1/users/@me/guilds`
- `GET /v1/guilds/{guild_id}`
- `PATCH /v1/guilds/{guild_id}`
- `POST /v1/guilds/{guild_id}/delete`
- `DELETE /v1/users/@me/guilds/{guild_id}`
- `POST /v1/users/@me/guilds/{guild_id}/messages/bulk-delete-mine`
- `GET /v1/guilds/{guild_id}/vanity-url`
- `PATCH /v1/guilds/{guild_id}/vanity-url`
- `GET /v1/users/@me/guild-visits`
- `DELETE /v1/users/@me/guild-visits/{guild_id}`
- `POST /v1/users/@me/guild-visits/{guild_id}/join`
### [http-api/instance.mdx]
- `GET /.well-known/fluxer`
- `GET /v1/instance/badges`
- `GET /v1/ip`
- `POST /v1/instance/setup/token-checks`
- `PUT /v1/instance/setup/account-identity`
- `GET /v1/openapi.json`
### [http-api/invites.mdx]
- `GET /v1/invites/{invite_code}`
- `POST /v1/invites/{invite_code}`
- `POST /v1/invites/{invite_code}/visit`
- `DELETE /v1/invites/{invite_code}`
- `POST /v1/channels/{channel_id}/invites`
- `GET /v1/channels/{channel_id}/invites`
- `GET /v1/guilds/{guild_id}/invites`
### [http-api/memes.mdx]
- `GET /v1/users/@me/memes`
- `POST /v1/users/@me/memes`
- `POST /v1/channels/{channel_id}/messages/{message_id}/memes`
- `GET /v1/users/@me/memes/{meme_id}`
- `PATCH /v1/users/@me/memes/{meme_id}`
- `DELETE /v1/users/@me/memes/{meme_id}`
- `POST /v1/users/@me/favorite-gifs/resolve`
### [http-api/messages.mdx]
- `GET /v1/channels/{channel_id}/messages`
- `POST /v1/channels/messages/bulk`
- `GET /v1/channels/{channel_id}/messages/{message_id}`
- `POST /v1/channels/{channel_id}/attachments`
- `POST /v1/channels/{channel_id}/attachments/complete`
- `POST /v1/attachments/refresh-urls`
- `GET /v1/channels/{channel_id}/attachments/{attachment_id}/{filename}`
- `POST /v1/users/@me/attachment-token`
- `POST /v1/channels/{channel_id}/messages`
- `PATCH /v1/channels/{channel_id}/messages/{message_id}`
- `POST /v1/channels/{channel_id}/messages/{message_id}/crosspost`
- `GET /v1/channels/{channel_id}/messages/{message_id}/crosspost-source`
- `DELETE /v1/channels/{channel_id}/messages/ack`
- `DELETE /v1/channels/{channel_id}/messages/{message_id}`
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/attachments/{attachment_id}`
- `POST /v1/channels/{channel_id}/messages/bulk-delete`
- `POST /v1/channels/{channel_id}/messages/purge`
- `POST /v1/channels/{channel_id}/messages/bulk-delete-mine`
- `GET /v1/channels/{channel_id}/messages/pins`
- `PUT /v1/channels/{channel_id}/pins/{message_id}`
- `DELETE /v1/channels/{channel_id}/pins/{message_id}`
- `POST /v1/channels/{channel_id}/pins/ack`
- `GET /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}`
- `GET /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/users`
- `PUT /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/@me`
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/@me`
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/{target_id}`
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}`
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions`
- `POST /v1/channels/{channel_id}/typing`
- `POST /v1/channels/{channel_id}/messages/{message_id}/ack`
### [http-api/oauth2.mdx]
- `GET /v1/oauth2/authorize`
- `POST /v1/oauth2/authorize/consent`
- `POST /v1/oauth2/token`
- `GET /v1/oauth2/userinfo`
- `POST /v1/oauth2/introspect`
- `POST /v1/oauth2/token/revoke`
- `GET /v1/oauth2/@me`
- `GET /v1/oauth2/@me/authorizations`
- `DELETE /v1/oauth2/@me/authorizations/{application_id}`
- `POST /v1/oauth2/@me/authorizations/revoke`
### [http-api/peer-to-peer-voice.mdx]
- `POST /v1/voice/p2p/connection-reports`
### [http-api/permissions.mdx]
- `GET /v1/guilds/{guild_id}/roles`
- `POST /v1/guilds/{guild_id}/roles`
- `PATCH /v1/guilds/{guild_id}/roles/{role_id}`
- `PATCH /v1/guilds/{guild_id}/roles`
- `PATCH /v1/guilds/{guild_id}/roles/hoist-positions`
- `DELETE /v1/guilds/{guild_id}/roles/hoist-positions`
- `DELETE /v1/guilds/{guild_id}/roles/{role_id}`
### [http-api/premium.mdx]
- `GET /v1/premium/price-ids`
- `GET /v1/premium/state`
- `GET /v1/premium/current-subscription-price`
- `PATCH /v1/premium/perks-disabled`
- `POST /v1/premium/customer-portal`
- `POST /v1/premium/grace/end`
- `POST /v1/premium/cancel-subscription`
- `POST /v1/premium/reactivate-subscription`
- `POST /v1/premium/change-subscription`
- `POST /v1/premium/cancel-pending-subscription-change`
### [http-api/read-states.mdx]
- `POST /v1/read-states/ack`
- `POST /v1/read-states/ack-bulk`
### [http-api/reports.mdx]
- `GET /v1/reports/flows/{target_type}`
- `POST /v1/reports/flows/message/submissions`
- `POST /v1/reports/flows/user/submissions`
- `POST /v1/reports/flows/guild/submissions`
- `POST /v1/reports/dsa/email/send`
- `POST /v1/reports/dsa/email/verify`
- `POST /v1/reports/dsa`
### [http-api/search.mdx]
- `POST /v1/search/messages`
### [http-api/streams.mdx]
- `PATCH /v1/streams/{stream_key}/stream`
- `GET /v1/streams/{stream_key}/preview`
- `POST /v1/streams/{stream_key}/preview`
- `POST /v1/streams/{stream_key}/preview/upload-url`
- `DELETE /v1/streams/{stream_key}/preview`
### [http-api/themes.mdx]
- `POST /v1/users/@me/themes`
### [http-api/thread-members.mdx]
- `PUT /v1/channels/{channel_id}/thread-members/@me`
- `PUT /v1/channels/{channel_id}/thread-members/{user_id}`
- `DELETE /v1/channels/{channel_id}/thread-members/@me`
- `DELETE /v1/channels/{channel_id}/thread-members/{user_id}`
- `GET /v1/channels/{channel_id}/thread-members/{user_id}`
- `GET /v1/channels/{channel_id}/thread-members`
- `PATCH /v1/channels/{channel_id}/thread-members/@me/settings`
### [http-api/threads.mdx]
- `POST /v1/channels/{channel_id}/messages/{message_id}/threads`
- `POST /v1/channels/{channel_id}/threads`
- `GET /v1/guilds/{guild_id}/threads/active`
- `GET /v1/channels/{channel_id}/threads/archived/public`
- `GET /v1/channels/{channel_id}/threads/archived/private`
- `GET /v1/channels/{channel_id}/users/@me/threads/archived/private`
- `GET /v1/channels/{channel_id}/threads/search`
### [http-api/unfurl.mdx]
- `POST /v1/unfurl`
- `GET /activitypub/actor`
- `GET /activitypub/actor/outbox`
- `POST /activitypub/actor/inbox`
- `GET /.well-known/webfinger`
### [http-api/users/content.mdx]
- `GET /v1/users/@me/mentions`
- `POST /v1/users/@me/mentions/read`
- `DELETE /v1/users/@me/mentions/{message_id}`
- `GET /v1/users/@me/saved-messages`
- `POST /v1/users/@me/saved-messages`
- `DELETE /v1/users/@me/saved-messages/{message_id}`
- `POST /v1/users/@me/messages/bulk-delete-mine`
- `POST /v1/users/@me/messages/delete`
- `DELETE /v1/users/@me/messages/delete`
### [http-api/users/current-user.mdx]
- `GET /v1/users/@me`
- `PATCH /v1/users/@me`
- `PUT /v1/users/@me/date-of-birth`
- `POST /v1/users/@me/claim`
- `POST /v1/users/@me/email-verification/send`
- `POST /v1/users/@me/email-verification/confirm`
- `DELETE /v1/users/@me/authorized-ips`
- `POST /v1/users/@me/disable`
- `POST /v1/users/@me/delete`
- `POST /v1/users/@me/terms-acceptance`
- `POST /v1/users/@me/profile-badges/preview`
- `POST /v1/users/@me/premium/reset`
### [http-api/users/data-harvest.mdx]
- `POST /v1/users/@me/harvest`
- `POST /v1/users/@me/harvest/filtered`
- `GET /v1/users/@me/harvest/latest`
- `GET /v1/users/@me/harvest/{harvest_id}`
- `GET /v1/users/@me/harvest/{harvest_id}/download`
- `GET /v1/harvest-downloads/{harvest_id}`
### [http-api/users/email-and-password.mdx]
- `POST /v1/users/@me/email-change/start`
- `POST /v1/users/@me/email-change/resend-original`
- `POST /v1/users/@me/email-change/verify-original`
- `POST /v1/users/@me/email-change/request-new`
- `POST /v1/users/@me/email-change/resend-new`
- `POST /v1/users/@me/email-change/verify-new`
- `POST /v1/users/@me/email-change/apply`
- `POST /v1/users/@me/email-change/bounced/request-new`
- `POST /v1/users/@me/email-change/bounced/resend-new`
- `POST /v1/users/@me/email-change/bounced/verify-new`
- `POST /v1/users/@me/password-change/start`
- `POST /v1/users/@me/password-change/resend`
- `POST /v1/users/@me/password-change/verify`
- `POST /v1/users/@me/password-change/complete`
- `POST /v1/users/@me/password`
- `GET /v1/users/@me/recovery-kit`
- `POST /v1/users/@me/recovery-kit`
### [http-api/users/gifts.mdx]
- `GET /v1/users/@me/gifts`
### [http-api/users/mfa.mdx]
- `POST /v1/users/@me/mfa/totp/enable`
- `POST /v1/users/@me/mfa/totp/disable`
- `POST /v1/users/@me/mfa/backup-codes`
- `POST /v1/users/@me/mfa/backup-codes/challenge`
- `POST /v1/users/@me/mfa/backup-codes/challenge/resend`
- `POST /v1/users/@me/mfa/backup-codes/challenge/verify`
- `POST /v1/users/@me/mfa/backup-codes/challenge/regenerate`
- `GET /v1/users/@me/mfa/webauthn/credentials`
- `POST /v1/users/@me/mfa/webauthn/credentials/registration-options`
- `POST /v1/users/@me/mfa/webauthn/credentials`
- `PATCH /v1/users/@me/mfa/webauthn/credentials/{credential_id}`
- `DELETE /v1/users/@me/mfa/webauthn/credentials/{credential_id}`
- `PUT /v1/users/@me/mfa/webauthn/two-factor`
- `GET /v1/users/@me/sudo/mfa-methods`
- `POST /v1/users/@me/sudo/email-code`
- `POST /v1/users/@me/sudo/webauthn/authentication-options`
### [http-api/users/notes.mdx]
- `GET /v1/users/@me/notes`
- `GET /v1/users/@me/notes/{target_id}`
- `PUT /v1/users/@me/notes/{target_id}`
### [http-api/users/private-channels.mdx]
- `GET /v1/users/@me/channels`
- `POST /v1/users/@me/channels`
- `POST /v1/users/@me/preload-messages`
- `POST /v1/users/@me/channels/messages/preload`
- `PUT /v1/users/@me/channels/{channel_id}/pin`
- `DELETE /v1/users/@me/channels/{channel_id}/pin`
### [http-api/users/push-notifications.mdx]
- `POST /v1/users/@me/mobile-devices`
- `POST /v1/users/@me/mobile-devices/unregister`
- `GET /v1/users/@me/mobile-devices`
- `DELETE /v1/users/@me/mobile-devices/{device_id}`
- `POST /v1/users/@me/push/subscribe`
- `POST /v1/users/@me/push/rotate`
- `GET /v1/users/@me/push/subscriptions`
- `DELETE /v1/users/@me/push/subscriptions/{subscription_id}`
### [http-api/users/relationships.mdx]
- `GET /v1/users/@me/relationships`
- `POST /v1/users/@me/relationships`
- `POST /v1/users/@me/relationships/{user_id}`
- `PUT /v1/users/@me/relationships/{user_id}`
- `DELETE /v1/users/@me/relationships/{user_id}`
- `PATCH /v1/users/@me/relationships/{user_id}`
- `POST /v1/users/@me/relationships/bulk-ignore`
### [http-api/users/settings.mdx]
- `GET /v1/users/@me/settings`
- `PATCH /v1/users/@me/settings`
- `PUT /v1/users/@me/settings/voice-activity-sharing`
- `PATCH /v1/users/@me/guilds/@me/settings`
- `PATCH /v1/users/@me/guilds/{guild_id}/settings`
### [http-api/users.mdx]
- `GET /v1/users/{user_id}`
- `GET /v1/users/{target_id}/profile`
- `GET /v1/users/check-tag`
### [http-api/webhooks.mdx]
- `GET /v1/guilds/{guild_id}/webhooks`
- `GET /v1/channels/{channel_id}/webhooks`
- `POST /v1/channels/{channel_id}/webhooks`
- `GET /v1/webhooks/{webhook_id}`
- `PATCH /v1/webhooks/{webhook_id}`
- `DELETE /v1/webhooks/{webhook_id}`
- `GET /v1/webhooks/{webhook_id}/{token}`
- `PATCH /v1/webhooks/{webhook_id}/{token}`
- `DELETE /v1/webhooks/{webhook_id}/{token}`
- `POST /v1/webhooks/{webhook_id}/{token}`
- `GET /v1/webhooks/{webhook_id}/{token}/messages/{message_id}`
- `PATCH /v1/webhooks/{webhook_id}/{token}/messages/{message_id}`
- `DELETE /v1/webhooks/{webhook_id}/{token}/messages/{message_id}`
- `POST /v1/webhooks/{webhook_id}/{token}/github`
- `POST /v1/webhooks/{webhook_id}/{token}/slack`
- `POST /v1/webhooks/{webhook_id}/{token}/instatus`
- `POST /v1/webhooks/{webhook_id}/{token}/libredesk`
### [media-proxy/routes.mdx]
- `GET /attachments/{path}`
- `GET /external/{signature}/{target}`
- `GET /themes/{path}`
- `GET /entrance-sounds/{user_id}/{filename}`
- `GET /avatars/{user_id}/{hash}.{ext}`
- `GET /icons/{guild_id}/{hash}.{ext}`
- `GET /branding/{entity_id}/{hash}.{ext}`
- `GET /branding-backdrops/{entity_id}/{hash}.{ext}`
- `GET /banners/{owner_id}/{hash}.{ext}`
- `GET /splashes/{guild_id}/{hash}.{ext}`
- `GET /embed-splashes/{guild_id}/{hash}.{ext}`
- `GET /role-icons/{role_id}/{hash}.{ext}`
- `GET /guilds/{guild_id}/users/{user_id}/avatars/{hash}.{ext}`
- `GET /guilds/{guild_id}/users/{user_id}/banners/{hash}.{ext}`
- `GET /emojis/{emoji_id}.{ext}`
- `GET /stickers/{sticker_id}.{ext}`
- `GET /{key}`
### [media-proxy/upload-relay.mdx]
- `PUT /v1/relay/{key}`
