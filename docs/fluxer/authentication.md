# Signing in to a Fluxer instance

## Which instance

An instance is where a person is: `https://fluxer.com` or a server of their own.
The address is trimmed, must be an absolute `https` URL, and may not carry
credentials, a query or a fragment. A trailing dot and a default port are
dropped; a non-root path is kept. Refusing an address creates no account.

A private, loopback or link-local address is refused unless the person has
allowed a local instance explicitly. That check runs on every connection and
redirect, not only at sign-in, so a name that later answers with a private
address is refused then.

## Discovery comes first

`GET <origin>/.well-known/fluxer` is read without a credential. Redirects are
bounded and checked; the body is bounded, its decompressed size is bounded, and
its JSON nesting is bounded. Only a document whose endpoints all validate, with
the schemes they must have and no credentials in them, is accepted.

The document decides what the sign-in form shows: whether the identity is a user
name, an email address or either; whether sign-up is open; whether a CAPTCHA is
asked for and which; whether a date of birth is; whether voice and GIF search
are on; and what the instance will accept in a message or an upload. The official
instance's settings are not assumed for anyone else's.

`endpoints.api_public` is the API for third-party user sessions, and Yapfast adds
`/v1` to it without doubling a base that already has it. `endpoints.api_client` is
the official apps' and `endpoints.api_transport` is the official desktop's; both
are validated or ignored, and neither is used.

A failure at this point is shown before a password is asked for.

## The credential classes

Fluxer has four, and they stay apart. Yapfast signs in as a person, with
`Credential::User`; a bot token, an OAuth2 application's bearer and an instance
administrator's key are `Credential::Bot`, `OAuth2` and `Admin`, and a route that
needs one of them is a typed refusal rather than a call the window can make. An
`ACCESS_DENIED` is shown, not retried with a different credential.

## Passwords, MFA, single sign-on

A sign-in is a state machine: `Start`, `SigningIn`, `Mfa`, `Captcha`, `Sso`,
`SignedIn`, `Failed` or `Cancelled`. A password is dropped the moment the request
that used it is built, so a later sudo request cannot be made convenient by
keeping one.

MFA is a six-digit authenticator code, a recovery code, or a security key. A
WebAuthn challenge is decoded and checked, then handed to the platform's own
authenticator as it stands: Yapfast never holds the key, and what comes back is
checked against the challenge it was asked for before the instance sees it. The
challenge must be base64url, and an answer to another challenge, or from another
key, is refused rather than sent on.

Single sign-on goes through the system browser and comes back to a loopback
address or a deep link with a state; the state is what proves the return is the
one this sign-in started. It is validated, and a state that does not match ends
the flow.

## Sudo mode

Some actions ask for a fresh proof on top of the session, which Fluxer calls sudo
mode. It is a `X-Fluxer-Sudo-Mode-JWT` header with an expiry; `Sudo::is_valid`
answers whether it is still good, and a request that needs one without it is
`Error::SudoRequired`.

## ALTCHA

Where an instance asks for a CAPTCHA, it is ALTCHA v2 with `PBKDF2/SHA-256`, and
the first post of a sign-in comes back as `CAPTCHA_REQUIRED` carrying the
challenge. The challenge is the parameters the instance signed — a nonce, a salt,
a cost, a key length and the key prefix to match — and they are carried back
unchanged, because the instance checks its own signature over them.

The answer is the counter whose `PBKDF2/SHA-256` key, derived from the nonce with
that counter appended and salted with the salt, starts with the prefix. The
derivation is `aws-lc-rs`'s, the C a browser's worker runs: a challenge at
`cost: 5000` solves in about a second, where the same rounds written here took
forty. The search is by time, not by count: an instance sizes its own challenge
so a browser's workers finish inside a few seconds, and one this derivation does
not solve inside its budget is shown to the person rather than retried. The
token goes in
`X-Captcha-Token` as base64 of `{"challenge": …, "solution": {"counter": …,
"derivedKey": …}}`, the same post goes again, and the challenge is single-use and
expires in ten minutes. An instance whose challenge names another algorithm, asks
for a key longer than one HMAC-SHA-256 block, or whose parameters are not hex, is
reported rather than guessed at. `captcha: none` is honoured: no browser challenge
is shown in its place.

## Where the token lives

In the OS credential store, under a key naming the account, the instance and
the user:

    yapfast-fluxer:<account>:<origin>:<user>

On Linux with no credential store running, as under WSL, it is a file only its
owner may read, `fluxer-tokens/<account>` in the data folder (`--data-dir`),
the way Matrix keeps its session there. A token file shared with the group or
others, or reached through a link, is refused rather than read. The list of
accounts, with no token in it, is `fluxer-accounts.json` beside it.

Memory holds a `Secret`, whose `Debug` prints `<redacted>` and whose bytes are
zeroed when it is dropped. Removing an account revokes its session where the
instance allows it, closes its Gateway and its voice connections, deletes its
credential and its disk cache, and leaves every other account untouched — including
one on the same instance.
