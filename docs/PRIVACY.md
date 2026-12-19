# Privacy in Phosphor Read

PDFs people struggle with are usually personal: tax forms, leases, medical and school
paperwork. So Read separates **security** (always on) from **convenience** (your choice,
off until you turn it on, and easy to find). This page walks through each small step.

## Always on

1. **No telemetry, no crash reporter, no account.** Read has no code that talks to a
   server. CI proves it: the self-test and main flows run with networking cut off
   (`unshare -rn`).
2. **Your original file is never changed.** Saves go to a new file such as
   `Lease (filled).pdf`. Read refuses to write over the file you opened, even through a
   symlink. Page tools (merge, split, rotate…) also write new files only.
3. **Saved copies are private.** Filled, signed or annotated copies are written as
   `0600` (only your user account can read them), because a filled tax form shouldn't be
   readable by every account on a shared computer.
4. **Passwords for locked PDFs** are kept in memory only while the file is open. They go
   to qpdf through a pipe, never on the command line where other programs could see it.
5. **Never runs as root.** Read refuses to start as root.

## Your choice: autofill profiles

Off by default. Nothing is stored until you open **Manage Autofill Profiles** and switch
it on. The switch is the first thing in that window, with these points next to it:

| Step | What Read does | Why |
|---|---|---|
| Off by default | No profile, no file, no keyring entry | Convenience is opt-in |
| Keyring check first | Before turning on, Read stores and removes a test key | So it fails plainly instead of storing data it can't protect |
| One file per profile | `~/.local/share/phosphor-read/profiles/<id>.prp`, mode `0600`, folder `0700` | Only you can read it |
| Encrypted | ChaCha20-Poly1305, a random 256-bit key per profile | A copied file is useless on its own |
| Key in the keyring | The key lives in your desktop keyring (GNOME Keyring, KWallet, or the Flatpak secret portal), never next to the file | Unlocks with your login, locks with it |
| Preview before filling | Every fill shows what goes where, with checkboxes | You decide, field by field |
| Undo | Ctrl+Z undoes a whole fill | Mistakes cost nothing |
| Save answers only when asked | "Save Answers to Profile" previews what would be kept | Nothing is learned behind your back |

### Deleting is permanent, and here's why that's true

When you delete a profile (or all of them), Read:

1. removes the profile's **key** from your keyring first,
2. overwrites the profile file with zeros, then
3. deletes the file.

Step 2 is a best effort only: SSDs and copy-on-write filesystems can keep old copies of a
file's blocks after it's deleted. That's why step 1 matters. Without the key, any copy
left on the drive is unreadable. This is called a crypto-erase. It also means **Read
itself can't bring a deleted profile back**, and the confirmation says so before you
delete.

Turning autofill off stops Read from using profiles, but doesn't delete them. To erase
them, use **Delete all profiles**, which is right there in the same window.

## Your choice: saved signature

When you draw a signature you can tick **Keep this signature on this computer**. It's off
by default. If you keep it, it's a PNG at `~/.local/share/phosphor-read/signature.png`,
mode `0600`. It **isn't encrypted** (the dialog says so), and you can delete it in Manage
Autofill Profiles.

## Your choice: Phosphor Link

Off by default. When on, Read opens `$XDG_RUNTIME_DIR/phosphor-read.sock`, mode `0600`
(only your user can connect). Nothing goes over the network.

- A connected model can read the open PDF's text and field **names**. It doesn't get
  what you typed into fields, or your profile values.
- `propose_fill` maps fields to profile **keys** ("Full name"). Read looks up the values
  itself and shows the preview. The model never supplies values.
- `open` asks you before opening a file. `show_answer` labels the text as AI output.
- Every proposal you accept or decline is logged in
  `~/.local/state/phosphor-read/journal.jsonl` (`0600`) with field IDs and keys, **never
  values**.

## Where everything lives

| What | Where | Mode |
|---|---|---|
| Settings | `~/.config/phosphor-read/settings.json` | default |
| Autofill profiles | `~/.local/share/phosphor-read/profiles/` | `0700` / `0600` |
| Profile keys | Desktop keyring, label "Phosphor Read autofill profile key" | keyring |
| Saved signature | `~/.local/share/phosphor-read/signature.png` | `0600` |
| Phosphor journal | `~/.local/state/phosphor-read/journal.jsonl` | `0600` |
| Bus socket (while on) | `$XDG_RUNTIME_DIR/phosphor-read.sock` | `0600` |

To remove everything: delete all profiles and the saved signature in the app (that
destroys the keys), then remove the three folders above.
