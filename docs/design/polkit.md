# Polkit authentication agent

Status: accepted (December 2026). The user chose: register automatically
when no other agent holds the session.

## What it does

When a program asks polkit for an action that needs a password (`pkexec`,
a disk utility, changing system settings), polkit asks the authentication
agent of the caller's session to prompt. Without one, those requests fail.

## How

- **Registration.** A thread connects to the system bus, serves
  `org.freedesktop.PolicyKit1.AuthenticationAgent` at
  `/dev/rashell/PolkitAgent`, and calls `RegisterAuthenticationAgent` for
  the `unix-session` subject of our session (`XDG_SESSION_ID`, else
  logind's session of our pid). polkit refuses a second agent per session,
  so when another agent (Mandara, polkit-gnome, …) is registered rashell
  stays quiet and tries again every 30 seconds.
- **A request** (`BeginAuthentication`) opens a dialog: the action's
  message, the identity to authenticate as (a choice when there are
  several admin users), a masked password field, Cancel. The D-Bus call
  is answered when the dialog ends; `CancelAuthentication` closes it.
- **The password never stays in rashell.** It goes to polkit's helper,
  which runs PAM and reports to polkit itself: the socket-activated
  helper (`/run/polkit/agent-helper.socket`, polkit ≥ 126: user name and
  cookie as lines, then the PAM conversation), else the setuid
  `polkit-agent-helper-1` (`/run/wrappers/bin` on NixOS, the polkit
  library directories elsewhere). rashell relays `PAM_PROMPT_ECHO_OFF`
  prompts to the dialog and the typed text back, line by line, and shows
  `PAM_ERROR_MSG` / `PAM_TEXT_INFO`. `SUCCESS` ends it; `FAILURE` lets the
  user try again (three tries).

## Security rules (as for the lock screen)

- The password lives in one `String`, zeroed after it is sent; never
  logged, never in IPC, widgets or the bus.
- The dialog is native (no widget code), keyboard-exclusive on the
  Overlay layer, and shows the requesting action id so a misleading
  message can be checked.
- Any error (helper missing, helper died, bad output) ends in failure:
  nothing is ever approved by rashell; only polkit decides.
- No caching of authorizations: that is polkit's business.

## Not done

- Fingerprint or other non-password PAM prompts beyond relaying text.
- A per-request "remember" option (polkit's `auth_admin_keep` covers it).
