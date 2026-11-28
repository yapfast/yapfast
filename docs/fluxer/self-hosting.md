# Self-hosted instances

Yapfast treats a server someone runs exactly as it treats Fluxer's own. An
instance is an address, discovery is the same document, and every endpoint comes
from it.

## The address

Type the origin, such as `https://chat.example.com`. It must be absolute and
`https`. Credentials, a query and a fragment are refused, and so is a bare host
name; a non-root path is kept, since an instance may say its discovery is under
one.

## A server on your own network

`http://` and private addresses are refused by default, because a token sent to
the wrong host is a token lost, and because a name that resolves to `169.254.169.254`
is not one to sign in to. Adding an account to such a server needs the
"allow local instance" choice, which is explicit and clearly warned.

With it, `http` and `ws` endpoints are accepted as well as `https` and `wss`, and
a private, loopback, link-local or unique-local address is reached. The check
still runs on every connection and on every redirect, using a fresh resolution,
so a name that starts answering with a private address after sign-in is refused
then rather than trusted.

Even then, a redirect that leaves `https` for a remote host is refused, a
token-bearing redirect across origins is never followed, and TLS verification is
never turned off.

## What the instance decides

Everything a person sees on the sign-in form and in a room comes from the
document, not from what Fluxer's own instance does:

- whether sign-up is open, by invitation, or closed, and whether it asks for a
  date of birth;
- whether the identity is a user name, an email address or either;
- whether single sign-on is offered, and whether a CAPTCHA is asked for;
- whether voice, GIF search and stickers are enabled;
- the longest message, the largest attachment and upload, and how many
  attachments one message may carry;
- notices the instance asks to show.

An instance that publishes no upload relay gets direct and multipart uploads. One
that publishes no administration API hides nothing, because nothing in the window
would use it anyway: `/v1/admin` is another credential class, and a route that
needs it is a typed refusal.

## Registration

`registration: open` offers to create an account, `invite` asks for an invite or
a registration URL, and `closed` offers sign-in only. A challenge this build
cannot answer stops sign-up and says so; it never falls back to a browser
challenge the person did not ask for.

## Discovery, again

The document is read at sign-in, at a controlled reconnect, and when an instance
answers that a capability or a version has changed. It is not polled. An account
stays pinned to the origin it signed in to, and a later document that names a
different one is not followed without the person saying so.
