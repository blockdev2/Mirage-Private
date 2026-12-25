# Changelog

Entries describe repository changes. Tagged releases are published as GitHub releases and the app's update page shows the top of the Unreleased section of the tagged commit.

## Unreleased

- Stream sound: an adaptive buffer on the viewer reorders, conceals and no longer cuts on every hiccup; the sharer repeats packets while there is loss and keeps picture and sound on one clock.
- A still screen keeps reaching viewers, including someone who joins while nothing moves.
- The microphone falls back to the default device when the chosen one is busy, deafen also silences watched streams, and the shared sound recovers if the audio service restarts.
- Lists such as permission queries are sent correctly, a raised identity level is saved, and a lost connection during a command is no longer swallowed.
- Files from the settings folder are never sent, received files are marked as downloaded from the internet, and avatars are checked against their hash.
- Audio settings apply as soon as they change. Files never follow you to another channel or person, replies go to the right conversation, and the saved history of one channel no longer shrinks because another is busy.
- Removing a server, a ban or a permission asks first; refusals from the server show a notice; dialogs close with Esc.
- A damaged saved server no longer takes the profiles with it; the tray icon comes back after Explorer restarts.

## 0.2.19

- **New screen share dialog:** what can be shared on the left; a preview of
  the choice, quality, sound and the buttons on the right.
- The call bar no longer has the "more options" button; settings stay on the
  gear.
- Dependencies updated: webrtc 0.21.2, rtc 0.21.4, serde 1.0.230 and small
  updates in the web interface and the probes. Dependabot version updates are
  off, since the repository keeps only `main` and `archive`.

## 0.2.18

- **Updates come from the repository's new address**, `pomishi/Mirage-Private`.
  Older versions still reach it through GitHub's redirect.

## 0.2.17

- Much more detail in the log file, above all on the sound of a screen share,
  from its capture to the viewer. It no longer records the server address.

## 0.2.16

- **Pokes now show up**, and stay until you answer or close them.
- **Private and server messages stay** when Mirage reconnects by itself.
- A crash is now noted in the log file.

## 0.2.15

- **The sound of a screen share no longer cuts out** every couple of seconds:
  it does not wait for large pictures to be sent any more.
- Large pictures leave in smaller bursts, which disturb the call less.

## 0.2.14

- **Sharing a window sends only that window's sound.** Until now it sent
  everything the computer played, as for a whole screen. Only the program that
  owns the window is heard (in a browser, that includes its other tabs). File
  Explorer windows, and programs that started Mirage, are shared without sound.
- **No silence when another program holds the chosen output.** Mirage plays on
  the Windows default output, says so, and returns to the chosen one when that
  opens.

## 0.2.13

- **Minimized, Mirage keeps working**: it reconnects by itself, sounds private
  messages and goes away when you leave.
- **After a short connection loss** Mirage reconnects properly, still muted or
  deafened for the others, instead of dropping the call or showing old streams.
- **Sound comes back** when the headset is unplugged and plugged in again, and
  choosing another output works during a call.
- **Permission values** changed by dragging or typing are now saved.
- **Two streams**: the second one's window stays open while the first is in
  fullscreen.
- **Files in the chat** are saved on the first try, and one that failed to load
  can be tried again.
- Closing a stream no longer makes the voice stutter.
- Muting in the middle of a sentence no longer leaves you shown as talking.
- Your profiles are never overwritten when their file could not be read.
- Monitoring a server through WebQuery survives a network failure.

## 0.2.12

- **Update checks no longer fail with error 403.** They use the release's
  download links, which GitHub does not count against its hourly limit.

## 0.2.11

- **Channels are entered with a double click**; one click now folds them.
  Double-clicking a saved server's channel connects straight into it, and its
  chat history moved to the right-click menu.
- **Muting quickly no longer gets stuck** showing you unmuted while nobody hears
  you.
- **Watch two screens at once**, each with its own volume, window and
  fullscreen.
- **No yellow border on Windows 10.** A game in exclusive fullscreen shared as a
  window comes out black (share the screen); rotated screens keep the border.
- **Your own share's preview is sharp** and shows the mouse pointer.
- **Server administration** has a side menu, an overview page (name, welcome
  message, limit, password and privilege keys), search, suggestions for
  permissions and a clearer ban list.
- **Sounds** when you mute, unmute or deafen, and when someone in your channel
  mutes or unmutes.
- **Updates** download by themselves and install the next time Mirage opens;
  opening the shortcut no longer closes a running Mirage.
- Mirage is named in the Windows volume mixer.
- Stream control tooltips are no longer drawn twice.

## 0.2.10

- **Tailscale is a fallback you can turn off.** When a viewer has no direct
  path, your Tailscale address is offered 4 s after they answer. Settings ->
  "Usar o Tailscale nas transmissões" off means it is never used, sharing or
  watching.
- A back-off on a shaky network no longer cuts the picture deeper than needed,
  a short pause is no longer made up with a burst of frames, and Tailscale
  addresses written inside a viewer's answer now wait like the others.

- The share picker is tidier: tabs show how many screens and windows there are,
  the dialog keeps one height, window cards name only the program, quality and
  sound sit in aligned rows, and the chosen source is named next to the share
  button. Previews appear one by one instead of all at the end.
- Removed the option to show the yellow capture border. Mirage now always asks
  Windows to hide it; Windows versions that cannot (Windows 10) still draw it.

- **Shares of busy screens no longer crawl and lag.** Since 0.2.6 the packets of
  a share left at 1 Mbit/s whatever its quality: the WebRTC library's pacer
  starts there and follows only changes of the bandwidth estimate, which on a
  good path stays at its starting value. The encoder went on at the full rate,
  so the picture fell further and further behind. The pacer now starts at the
  share's own rate, with room for sound and retransmissions. Through a TeamSpeak
  6 server, a busy 30 fps test window went from 5 decoded frames per second
  (0.2.9) to 30. The rate still falls to its floor on a path losing 30% of the
  video packets.

- **Screen shares connect in cases where they gave up.** A failed share in a
  0.2.8-era log showed every path abandoned about 1.6 s after it was first
  tried: the ICE library stops after 8 checks, for good, while Mirage waited 20 s
  for the viewer. Sharing and watching now keep trying for those 20 s. Tailscale
  is also a fallback again: it is offered only when no direct path connected
  within 4 s, so it no longer wins over the internet, and friends whose routers
  allow no direct path still get a picture. The setting now means "use Tailscale
  from the start". Failed sends from virtual network adapters no longer flood
  mirage.log. Verified through a TeamSpeak 6 server (6.0.0-beta15) with test
  identities: a viewer on another machine had no direct path, and Tailscale
  connected 0.3 s after the 4 s wait. A path that opens after 4 s also connects
  in a local test that failed before. Not verified: an official-client viewer
  known to be one, and the picture as that remote viewer saw it.

- **Shares reach the chosen frame rate.** A 30 fps share of a 60 Hz screen went
  out at about 24: each frame that came slightly late pushed the next one past
  its turn. Frames are now taken on a steady grid. Measured through a server,
  0.2.9 sent about 24 frames per second and this version 30.

- Server administration now checks your effective powers before showing
  permission and moderation controls. Permission edit controls appear only
  when the server's grants and target limits allow them; anything that cannot
  be confirmed stays read-only.

## 0.2.9 and earlier

- Enable Tailscale for new screen-share connections in Settings when a VPN
  route is needed. The viewer distinguishes connection failure from a
  connection that never delivers its first picture.

- Screen sharing uses the system capture border on Windows versions where it
  cannot be hidden. Capture pacing counts from frame start so encoding time
  does not unnecessarily lower the frame rate. (Mirage 0.2.9)

- Saved servers can now show live channel presence via WebQuery or an opt-in
  audio-free connection. Multiple saved server trees can stay expanded.
- A local sound plays when another participant starts sharing in your channel.
- Empty push-to-talk bindings and microphone mute now block local transmission.
  The share picker only starts a source on the active tab.

- **A prévia da sua transmissão ficou mais fluida.** O painel da transmissão atualiza a cerca de 15 vezes por segundo e a prévia no palco a cerca de 10, contra cerca de 5 antes. A captura agora estica a tela direto para o tamanho pequeno, sem copiar antes a tela inteira, o que reduz o atraso de cada quadro. A prévia é uma cópia local da tela, com menos detalhe que o vídeo enviado: serve para conferir o enquadramento, não a qualidade final.

- **Clique simples expande, clique duplo conecta.** Na lista de servidores, um clique abre ou fecha o estado salvo do servidor; dois cliques rápidos iniciam a conexão. Servidores favoritos e recentes seguem a mesma regra.

- **Servidores salvos continuam na lista.** Todo servidor em que você já entrou fica na barra lateral mesmo desconectado, com o último estado visto: canais, quem estava em cada canal, mute, ausência e cadeados. Ao desconectar, a árvore do servidor continua aberta com o último estado. Clique no servidor para abrir a árvore salva e clique num canal para ler o histórico local de mensagens, em modo somente leitura. O servidor conectado continua atualizando ao vivo em qualquer tela; o estado é gravado ao desconectar e ao sair. "Conectar" retoma a sessão normal e "Remover servidor" apaga o estado e as conversas daquele servidor. Apenas o chat de canal é restaurado offline; conversas privadas e do servidor não são salvas.

- **Expand the stream and hide the participants.** A focus button in the stream's bottom-right controls hides the participant cards and gives their height to the stream stage; on wide windows the stage can also use the full main-area width. The chat and call controls stay where they are, even in a short window. The same button restores the cards, and the mode ends with the stream.

- **Screen shares no longer go through Tailscale.** A friend's 0.2.7 log showed the share path as "host (100.64/10)" at both ends: both Mirage peers offered their Tailscale address and ICE chose the tunnel, which went through Tailscale's rate-limited relays, so the viewer lost most packets and the picture was unwatchable, while the official client (libwebrtc ranks VPNs last) used the internet. The publisher now leaves Tailscale addresses (100.64.0.0/10, fd7a:115c:a1e0::/48) out when it has any other address; `MIRAGE_STREAM_VPN=1` keeps them. Watching is unchanged. Not verified between the two friends yet.

- **A viewer's keyframe request is answered, and the share log shows the network path.** A friend's log from 0.2.6 showed the viewer asking for a new picture (PLI/FIR) five times in five seconds and getting no keyframe during a lossy stretch: the publisher ignored those requests until the next scheduled keyframe (every 2 s, and a keyframe lost in the same stretch needs another). Requests now reach the share worker through an interceptor and force a keyframe at once. The share log also gains a `screen share path` line every 5 s with the candidate kinds, address families, whether an end is in 100.64.0.0/10 (Tailscale or carrier NAT) and the round trip (never an address), plus `feedback`, the packets the viewer's congestion reports covered, so a path through a relay and a viewer that sends no feedback can be told apart. Verified: on a loopback path losing 30% of the video packets the send rate fell from 4500 to the 300 kbit/s floor with feedback arriving; the 20% loss test still decodes every frame. Not verified: why the real path lost packets, and that the rate reacts the same way over the internet (the 0.2.6 log kept `target_kbps` at 4500 through the lossy stretch).

- **Screen shares adapt to the viewer's connection.** A share went out at a fixed bitrate (3 Mbit/s by default, per viewer) and never slowed down, so one viewer on a lossy or slow path saw smeared, pixelated video until the next keyframe, while the official client (libwebrtc) adapts. The publisher now runs Google congestion control with a pacer: the viewer reports arrivals (transport-cc, which the official client supports), the send rate follows the path, and the hardware encoder is switched to constant bitrate and retargeted live (no restart, no keyframe) to the slowest connected viewer's rate, never above the chosen quality. The rate is logged every 5 s as `target_kbps` in the share line of mirage.log. `MIRAGE_NO_CC=1` turns it off. Verified: a loopback stream with the new publisher, and the real encoder dropping from 2.6 to 0.6 Mbit/s under a cap and recovering. Not verified: an official-client viewer on a lossy path (it must send transport-cc feedback for the rate to move; without feedback the stream stays at the chosen quality, as before).

- **Chat pictures show again, and the official client can open them.** Pictures in the native chat showed a red triangle: egui had no loader for local files, and `file://C:/…` was read as a network host. Mirage now sends pictures as `ts3file://` links, which the official TS6 client shows as a download card (it ignores `[IMG]ts3image://`). Pictures sent from the official client still need a myTeamSpeak account and are shown by name only.

- **The stream overlay hides while you watch.** The AO VIVO badge, the close and pop-out buttons and the volume bar fade out after 2.5 seconds without mouse movement, and come back when the mouse moves over the picture, like a video player. The cursor hides with them.

- **Watching a friend's stream works again.** 0.2.3 left Tailscale addresses out of streams, but friends on one tailnet may have no other path, so watching an official-client stream never connected. Tailscale is used again for watching and sharing, and the viewer gathers candidates the way 0.2.2 did. Verified by watching an official-client stream from a separate test identity.

- **Watching and sharing take the paths the official client takes.** Peers listened on IPv4 only and on every interface, VPN tunnels included. They now listen on each usable address, IPv6 included (the official client offers IPv6, often the only direct path between homes behind carrier-grade NAT), and leave out Tailscale and carrier-NAT addresses (100.64.0.0/10, IPv6 ULA) as libwebrtc ranks VPNs last: two peers on the same tailnet could connect through its relays, a slow and lossy path that made the picture bad. Loopback and link-local addresses are skipped too. Each remote candidate is now logged by kind (for example "udp srflx ipv6"), never by address. Verified with two test identities through a real server (picture, sound, IPv4 and IPv6 candidates), an IPv6-only loopback stream, and a 20% packet-loss path where retransmission kept all 180 frames decoding.

- **Screen share sound is part of the stream, not your voice.** It used to be mixed into the microphone and passed through its voice gate, so it only went out while the sharer spoke. The official TS6 client sends a share's sound on the stream's own WebRTC audio track (its shares arrive with 50 Opus packets a second there), and Mirage now does the same: the publisher offers a send-only Opus stereo section like the official one, `ts6_audio::loopback` keeps the sound stereo, and the share worker encodes it (`SoundEncoder`, music mode, 128 kbit/s by default) and sends it to every connected viewer. The microphone path no longer has a stream mode. "Personalizado" picks the sound's bitrate (64 to 320 kbit/s). Verified Mirage to Mirage on loopback (picture and a tone both arrive); not yet heard by the official client.
- **The voice quality setting is gone.** Voice always goes at 64 kbit/s, clear speech, and every frame is capped to fit a TeamSpeak voice packet (at most 500 bytes; bigger frames never reached listeners, which is why voice above about 128 kbit/s cut out). The only sound quality to choose is the screen share's ("Som" in "Personalizado"). An old saved voice bitrate is ignored.

- Fixed: "Reiniciar e atualizar" now reopens Mirage by itself; since 0.1.6 the tray kept the old version running. Updating from 0.2.1 or earlier still needs "Fechar Mirage" in the tray menu once.

- Fixed: the "Administração" button showed garbled characters in 0.2.0.

- New home screen: a centered launcher with a greeting, one address bar with Conectar at its end, small pills for "Entrar como" (with profile pictures), password and favorites, and your recent servers below. Enter on an empty field reconnects to the last server.

- Closing the window now hides Mirage next to the clock and the call goes on; right-click its icon for "Abrir Mirage", "Procurar atualizações" and "Fechar Mirage". Turn it off in Ajustes → Perfil → Janela.

- Updates are now found: the app checks the releases of the Mirage repository. Installs from 0.1.4 or earlier must run this Setup once.

**Screen sharing now works with the official TeamSpeak client, both ways.**

- Share quality "Personalizado": pick resolution (360p to the screen's own), 5/30/60 fps, bitrate with − and +, and the sound bitrate; the share settings are remembered.
- Voice bitrate up to 320 kbps (presets or a custom value) in Ajustes → Áudio.
- See your own share (click your live card), pop any stream out into its own window, and no black bars around the picture.
- The share button is green while sharing; the yellow Windows border can be turned off (Windows 11).
- Computer sound in a share no longer lights up your own "speaking" mark.
- Redesigned Atualizações page; updates are checked on start and once a day; new installer animation.
- Watch the official client's share inside Mirage, with its sound, volume, mute and fullscreen.
- Share a whole screen or a single window, picked from live previews, in five quality levels up to the screen's own resolution at 60 fps (changeable while sharing), and optionally send the computer's sound (everything except Mirage).
- New app icon: the Mirage symbol (palm, sun and island) on the executable, the window, the taskbar and the installer.
- Fixed: no video on computers with two GPUs, watching the same share a second time, and choppy video in busy scenes.
- Fixed: freezes of about 20 s while watching, a crash when a share was started again, and nicknames must have 3 to 30 characters.
- Known limits: a very slow connection to the server (for example some VPNs) makes the official client ignore your share; the sound goes to everyone through your voice, so a server-muted microphone silences it.

### Details

- **App icon.** The icon is the logo's symbol without the wordmark, white on a dark rounded square, at 16 to 256 px (`apps/desktop/assets/icon.ico`, `icon.png`, and `installer/mirage.ico`). `apps/desktop/build.rs` compiles it into the executable with the Windows SDK's `rc.exe` (no new crate; without the SDK the build goes on with no file icon) and the window sets it at run time. Workspace version 0.1.3.
- **Screen sharing fixes and a new picker.** Computers with two GPUs of one vendor (an integrated Radeon plus a Radeon card here) sent no video: the integrated GPU's H.264 encoder accepted the capture device, took one picture and went quiet. `ts6-capture` now keeps the encoders whose PCI device path names the capture GPU (`MFT_ENUM_HARDWARE_DEVICE_PATH`, unit-tested; on this machine 0 units became 87 in 5 s). The picker is a dialog with "Telas" and "Janelas" tabs of live previews (GDI thumbnails taken off the interface thread every 2 s), the quality row and the sound switch; while sharing, the button opens a panel with the live preview, viewer count, quality, "Trocar tela" and "Parar" instead of stopping at once. A new "Original" preset shares the screen's own resolution up to 4K at 60 fps and 20 Mbit/s (not yet watched from the official client at 4K), and `share_quality` changes the preset of a running share by rebuilding only the encoder, so viewers stay connected. Watching: the official client never accepts a second answer from a viewer that left, so watching the same share again stayed on "Conectando"; stopping now hides a connected stream (no decoding, no sound) and watching it again shows it at once, at the cost of the video still arriving while hidden. A renegotiation offer on a live connection is answered on that connection. Busy video froze because packets were lost inside the machine (up to 1533 of 5226 in 5 s): every WebRTC socket now asks for 8 MiB buffers, frames keep decoding through a loss while a keyframe is requested, frames move to the view without a copy, and dev builds optimize dependencies. Verified headless with a separate test identity against the official client: three watch/stop/watch rounds all played, the later ones at once, at about 38 fps with no skipped frames. Share-stage logs written by the bridge loop now reach `mirage.log` under the default filter.
- **Share the computer's sound.** The share picker has "Enviar o som do computador". Like the official client, the sound travels inside the Opus voice channel (the WebRTC audio section stays inactive; `setupstream` announces `audio=1`). `ts6_audio::loopback` captures WASAPI process loopback excluding Mirage's own process tree (so the call's voices are never sent back), `ts6_audio::system_audio` queues it, and the microphone pipeline mixes it into every frame in a new stream mode: the microphone is heard only while push-to-talk is held (or always without a key), the stream sound passes either way, a voice gate at -55 dBFS replaces the downstream push-to-talk gate, and a computer without a microphone sends the sound over silence. Verified on this Windows 10 (build 19045): sound from an unrelated process is captured while the excluded process is not, and a real end-to-end test turned a tone into 187 Opus voice packets with a key bound and not pressed and no microphone. Not verified: that the official client plays it as the sharer's voice. Limits: with the microphone muted on the server the voice is dropped and so is the sound; the whole computer's sound is sent, not one application; it stops when the share stops.
- **Quality choice for sharing, and a crash fix.** The share picker has four presets: Leve (720p30, 1.5 Mbit/s), Padrão (720p30, 3 Mbit/s, what shares used before), Alta (1080p30, 6 Mbit/s) and Máxima (1080p60, 9 Mbit/s); `share_start` takes `quality`. Every preset was encoded on this machine's hardware encoder (ignored test `quality_presets`); the 1080p levels declare H.264 level 3.1 in the SDP and were not watched from the official client. While measuring, starting a capture for the second to fourth time in one process crashed with an access violation inside `windows-capture` (a cached WinRT factory outliving its COM multithreaded apartment); `ScreenCapture::start` now keeps the apartment alive with `CoIncrementMTAUsage`, and the test starts and stops captures repeatedly (10 in a row passed). This affected stopping and restarting a share in the app.
- **Share one window instead of a whole monitor.** The share picker lists screens and open windows (title, app, size; minimized and shell-hidden windows are left out). `ts6-capture` gained `CaptureSource` (monitor or `HWND`), `list_windows` and capture through Windows Graphics Capture's window path; the bridge command `share_start` takes `window` (a handle) next to `monitor`. Checked on the real desktop with an ignored test that encoded a browser window (first unit a keyframe); not yet watched from the official client. If the window closes the share ends.
- **Stream viewer controls.** While watching a screen share the stage has a volume slider (0-200%), a mute button and a fullscreen button (also double click; Esc leaves). Volume and mute live in `ts6_audio::stream_audio` (atomics, applied in the playback callback) and reset when Mirage restarts. The corner glyphs are painted, so no icon font change. Unit-tested (gain, clamp, mute) and photographed in the real window against a local server (viewer, controls, fullscreen and Esc).
- **Backend: why a connection ended, and channel passwords.** When the session ends because of a connection error the status the frontends receive now says why (`connection closed: <library error>`) instead of a bare "connection closed". `join` takes an optional `password` (sent as `cpw` on `clientmove`, only when non-empty) and snapshot channels carry `has_password`; frontends do not ask for the password yet. Unit-tested only: no live server run, and what the library reports for a kick or a ban was not observed.
- **Server administration.** Right-click a channel to create a subchannel (with an optional password), edit or delete it; right-click a person to poke, kick (from the channel or the server) or ban them; the sidebar's "Administração" opens a window with the server groups, each group's permissions (change a value, remove, set one by name) and the ban list. Channels with a password show a lock and ask for it when you join. Behind it is one typed `admin` bridge command (`ts6_core::admin::AdminOp`: channel create/edit/delete/move, kick, ban, ban list/remove, move, poke, server edit, privilege key, server and channel groups, and permissions of groups, channels and clients); arguments are validated locally and the server decides, so a refusal comes back with the missing permission's number and is shown in Portuguese. The list replies are handed up by a small patch of the vendored `tsclientlib` (`client/UPSTREAM.md`). Checked against a throwaway loopback server with `scripts/check_admin.py` (refusal without rights, privilege key, 8 groups and 281 permissions listed, channel create/edit/permission/delete, move, poke, ban, ban list and removal) and in the real window (menus, dialogs, groups and permissions, a protected channel created and joined with its password, a kick). Not covered: creating or deleting groups, assigning people to groups from the UI, client and channel permission screens (the commands exist), per-channel-group management, and a server that grants less than the first administrator's rights.
- **Private and server-wide messages.** `chat` takes `scope` (`channel`, the default, `server` or `private`) and, for private, `client`; incoming `chat` events carry `scope`, `from_id` and, for private ones, `peer_id` (the sender, or who we wrote to) and an empty `channel`. A recipient who is not on the server (or is you) is refused locally with `stale_client`. In the native client, right-click a person → "Mensagem privada" (or pick "Todo o servidor") in the "Para" row above the composer; private and server-wide messages show in the room's history tagged "privado", "privado para X" or "servidor", are not saved to disk, and attachments still go to the channel only. Checked with `scripts/check_direct_chat.py` against a throwaway server (private both ways, server-wide as an administrator, missing recipient refused, channel message unchanged) and in the real window (menu, target chip, sent and received tags). A default guest may be refused a server-wide message by the server (`not_confirmed`). Not covered: a per-person conversation list or unread badge, notifications, history across restarts, and the browser frontend (it ignores these messages).
- **Away status and a person's server groups.** The `away` bridge command (`away` true/false, optional `message` up to 80 bytes) sends `clientupdate client_away`; snapshots carry `away` for every client. In the native client, clicking your name in the sidebar's user card offers "Ficar ausente" / "Ficar disponível", and people who are away show dimmed with "(ausente)". The person menu has "Grupos do servidor", a dialog of the server's regular groups with a check box each (add or remove that person; it reads `server_groups` and `client_server_groups` and sends `server_group_add_client` / `server_group_remove_client`); it needs the person's database id, which the desktop protocol now reads. Checked live: the away flag round trip between two bridges, the menu and the away tag in the real window, the groups dialog against a throwaway server as an administrator. Not covered: an away message typed in the UI, automatic away after idling, creating or deleting groups, channel groups and per-person permission screens.
- **Private message alert.** A private message from someone you are not already writing to shows a toast, "Mensagem privada de X", for 10 seconds with a "Responder" button that points the composer at that person; a window that is not in front also asks for attention on the taskbar. Checked in the real window against a throwaway server (toast, answer, the reply reached the sender). Not covered: sound, a per-person unread count, and an alert while the window is minimized beyond the taskbar request.
- **Reconnecting by itself.** When the connection to a server is lost (a timeout, a network drop, a server shutdown) the native client tries to come back: up to 8 attempts, waiting 3, 6, 12, 24 and then 30 seconds, shown on the connect card as "Reconectando a <servidor> (tentativa N de 8)" with a "Cancelar" button. A kick or a ban is never retried, leaving on purpose does not retry, and choosing another server cancels it. The rules (`app/reconnect.rs`) are unit-tested; checked in the real window by killing a local server and starting it again (the app showed attempt 5 of 8, then returned to the room on its own). After a reconnection it goes back to the channel you were in when that channel still exists, is not locked and you are not already there. It sends the server password the session was joined with (kept in memory only, never read from the form), stops at once when the server refuses for good (ban, wrong password, identity level) and "Cancelar" also leaves a server an attempt had already reached. Found by an independent review of the branch. Not covered: keeping the draft, the browser frontend, and a long outage (it gives up after about three minutes).
- **Editing a channel sends only what changed.** The edit dialog used to repeat the channel's name even when only the topic changed, which a server may refuse as "name in use"; it now sends the changed fields only and nothing at all when nothing changed (found by the same review; not reproduced on a TS6 server).
- **Screen share leaves a trail in `mirage.log`.** `%APPDATA%/ts6client/mirage.log` now records each stage of a share or watch (a viewer asked, signal received, what was sent every 5 s, kind of each local ICE candidate such as host/srflx, connection state, why a watch failed), with no addresses, SDP or chat. When a friend cannot watch over the internet, that file from both sides shows where it stopped.
- **Whispering.** Right-click a person, "Sussurrar para esta pessoa": your voice then goes only to the people you picked (add more the same way) instead of the channel, until you stop. A red speaker button joins the call controls while it lasts (its tooltip names who hears you; one click stops it), and a person who leaves the server drops off the list. The bridge `whisper` command (`clients`, `channels`; both empty goes back to the channel) sends voice as whisper packets. Checked by `scripts/check_whisper.py` on a throwaway server (the channel hears a tone, then only the target, then the channel again), unit tests and window screenshots. Not done: a hold-to-whisper key, whisper to channels or groups from the window, and receiving UI beyond the sound already played.
- **Permissions of a channel or a person.** Right-click a channel ("Permissões do canal") or a person ("Permissões da pessoa"), or use the new "Canais" and "Pessoas" tabs of the administration window: the same list with edit, remove and add as for groups, for the permissions set directly on that channel or person. A list the server reports as empty (`DatabaseEmptyResult`) now shows as empty instead of an error. Checked by `scripts/check_admin.py` (a permission set on a person, listed and removed) and in the real window.
- **Channel groups can be managed.** The administration window has a "Grupos de canal" tab beside the server groups: "Novo", "Renomear" and "Excluir" for regular channel groups (templates are left alone) and the same permission list with edit, remove and add as the server groups. The bridge `admin` command gained `channel_group_create`, `channel_group_rename` and `channel_group_delete`. Checked by `scripts/check_admin.py` on a throwaway server (create, rename, permission set/list/remove, delete), unit tests and window screenshots.
- **Channel groups can be assigned.** Right-click a person, "Grupo no canal": the window lists the server's regular channel groups, marks the one the person has in their channel and changes it with one click (the mark follows the server's own announcement). Snapshots carry `channel_group` for every client; the bridge `admin` command already had `set_channel_group`. Checked by `scripts/check_admin.py` on a throwaway server and in the real window.
- **Others' away messages are shown.** The room card of a person who is away says "ausente: <message>" beside the name (cut short if long), and hovering their row in the channel list shows the whole message. The snapshot's clients gained `away_message` (absent when they left no text). Checked on a throwaway server (`scripts/check_direct_chat.py`) and in the real window.
- **Server groups can be created, renamed and deleted.** The administration window ("Grupos e permissões") has "Novo", and "Renomear" and "Excluir" for the chosen regular group (templates and query groups are left alone); deleting asks first and removes the group from whoever still has it. The bridge `admin` command gained `server_group_create`, `server_group_rename` and `server_group_delete`, validated like the others. Checked by `scripts/check_admin.py` on a throwaway server (create, list, rename, delete) and unit tests.
- **Unread private messages.** A new private message plays the system notification sound (Windows) and adds a chip with the person's name and a count beside "Para" in the composer; one click opens the conversation and clears it. The chip also goes away when the person leaves the server.
- **Away message and automatic away.** The status menu (click your name in the sidebar) takes an optional message (up to 80 bytes) when you go away. Settings, under the profile, has "Ficar ausente sozinho" (never, 5, 10, 15 or 30 minutes; off by default): after that long without keyboard or mouse input anywhere on the computer (Windows `GetLastInputInfo`) the client goes away, and comes back at the first input; an away you chose yourself is never undone, and talking counts as being there. The decision (`app/idle.rs`) and the tick-count wrap-around are unit-tested; the status menu with a message was checked in the real window. The automatic path was run live with the debug idle override (below): away within one check after the idle time passed the limit, back when it dropped; reading the system's real idle time (`GetLastInputInfo`) was not exercised. Not covered: other people's away messages are not shown anywhere yet, and non-Windows systems never go away by themselves.
- **Why you were removed.** When a kick, a ban, a shutdown or a timeout ends the session the status now says so and the hub shows it in Portuguese ("Você foi expulso do servidor por Ana."). Checked live with a kick.
- README, compatibility matrix and crate notes no longer say screen sharing is unimplemented or untested against the official client.
- **Stream audio is played.** Watching a screen share now decodes the stream's stereo Opus track (with concealment of short gaps), downmixes it to mono and mixes it into the playback next to voice (`ts6_audio::stream_audio`, 60 ms prebuffer, 300 ms cap). The loopback test now sends a 440 Hz tone and asserts it reaches the playback mix. No separate volume or mute for stream audio yet, and it is not verified against the official client with real sound. The loopback viewer test also repeats its clip until the connection is up (it failed about 1 run in 3 when ICE took longer than the 3 s clip).
- Viewer: the decode queue holds 30 access units instead of 4. With the packet window fixed, the log showed no lost packets but short freezes when keyframes (slow to decode) filled the 4-slot queue, which forced a wait for a keyframe the official client rarely sends.
- **Fix freezes of about 20 s while watching a stream.** The viewer reassembled frames with a 64-packet window, smaller than a 1080p keyframe, so every keyframe after the first was dropped and the picture stayed frozen until the sender produced another one by itself. The window is now 4096 packets with a 500 ms bound; a unit test packs a 250 KB keyframe into about 210 packets. Confirmed against the official client: no freezes in a 2-minute run.
- Desktop: saved profiles whose nickname is shorter than 3 characters are tagged "inválido" in the profile list and a red hint says so under the list.
- SDP shaping: the official client accepted only the highest layout (level 5, with `rtcp-xr`/`rrtr`) as an answer, so `next_level` no longer cycles and always writes level 5 (`MIRAGE_SDP_LEVEL` still pins another). Without it the official publisher never applied the Mirage viewer's answer, which is why watching its screen stayed on "Conectando à transmissão…". Measured from the official log (one accepted answer, two refused), not yet confirmed by a fresh run.
- **Screen share against the official client: two causes found in its log.** (1) It only decodes H.264 High (`640c1f`); the publisher offered Baseline (`42e01f`), so it connected but never showed a picture. The offer is now `640c1f` and the encoder requests High (verified: real capture emits `profile_idc=100`). (2) The viewer's NV12 to RGBA conversion took about 70 ms per 1080p frame, which capped playback near 14 fps and froze it through dropped keyframes; it is now fixed point over up to 4 threads (about 1.9 ms). Viewer connection state and decoder throughput are logged at info level; `MIRAGE_LOG_FILE=<path>` writes the log to a file because the desktop exe has no console. Not verified: a full run against the official client after these fixes; whether the stream still drops.
- **Nicknames need 3 to 30 characters.** The server answers `ParameterInvalidSize` outside that range (measured against a loopback server: 1 and 2 characters and 31 refused; 3, 30 and 30 emoji accepted; counted in characters after trimming, not bytes). `ts6_core::check_nickname` is used by the bridge on connect and rename, and the desktop blocks Conectar, the profile dialog and the Ajustes rename with a pt-BR message (a saved profile that is too short also blocks connecting until edited).
- **Experiment, unverified against the official client:** the official TeamSpeak client logs `SetRemoteDescription CALL … OK` for its own SDP but never for ours, in both directions, so screen share did not work with it either way. `ts6-stream` now rewrites our SDP to the Chrome layout (`sdp.rs`, six cumulative levels cycled per negotiation, or pinned with `MIRAGE_SDP_LEVEL`), offers an inactive Opus section and a send-only video section like the official publisher, and uses the m-line index as candidate `mid`. Chromium accepts every level; the official client is untested. Details and how to read the result in `docs/persistent-chat-and-streaming-research.md`.
- Screen share and viewer peers now gather ICE candidates with the three STUN servers the official TeamSpeak client uses (`ts6_stream::configuration`; loopback-bound peers use none), so a connection across two home networks has a chance. Not tested across a NAT yet; no TURN relay.
- **Screen sharing connected to the TeamSpeak session (stage 3).** The desktop call controls now have a working share button: it opens a monitor picker (pt-BR), then the bridge starts the monitor capture and hardware H.264 encoder, announces the stream with `setupstream` (type 2, P2P, no audio) and, for every `notifyjoinstreamrequest`, builds a `ts6-stream` publisher whose offer goes out in `respondjoinstreamrequest`; the viewer's answer and candidates return through `streamsignaling`. The picture is captured and encoded once and the same units go to every connected viewer (at most 4, further requests get `decision=0`); a viewer that joins gets the newest keyframe at once, and no delta is sent before a keyframe. Leaving the channel, a disconnect, a server-side stop or a capture failure ends the share (`stopstream` when the stream id is known). New bridge command/event pair: `share_start { monitor }` / `share_stop` and `share_state { state, reason, viewers }`. `ts6-core` now parses `notifystreamclientjoined`/`notifystreamclientleft` and the `is_remove` flag. **Verified:** unit tests of the signaling state machine, the publisher worker against a loopback `ts6-stream` viewer, and (ignored test, run once on one machine) the real monitor capture and hardware encoder through the worker to a loopback viewer. **Not verified:** any run against a real TeamSpeak server, any official-client viewer, a second machine or NAT, the picker window on screen, audio (none is sent). The native viewer in this repository still does not connect to the official client, so share interoperability with it is an open risk of the same kind. A perfectly still screen produces no new units after the first keyframe.
- **Installer and in-app updates.** Mirage now ships as a per-user Windows installer built with Velopack (`scripts/pack_installer.ps1`, animated splash and icon in `installer/`, assets drawn by `scripts/make_installer_assets.py`). The new `release.yml` workflow packs and publishes a GitHub release when a `v*` tag is pushed (optionally to another repository through the `RELEASES_REPO` variable and `RELEASES_TOKEN` secret); `build.yml` packs the installer on every run. The desktop app calls `VelopackApp::build().run()` first in `main`, checks the public releases page once shortly after start (a toggle in Ajustes turns it off; stored as `skip_update_check`), and updates from Ajustes → Atualizações (download, then "Reiniciar e atualizar"; deltas when available). A portable copy cannot update itself and links to the installer. `MIRAGE_UPDATE_URL` points an installed app at another feed or a local folder; debug builds accept `MIRAGE_DEV_UPDATE=available|uptodate|failed|checking|downloading` to preview the page. Verified locally end to end (install 0.1.0, update to 0.1.1 from a folder feed, restart, uninstall) with a debug build; not verified against GitHub, a signed binary, or a published release. Installers are unsigned (SmartScreen warns). See `docs/RELEASING.md`.
- Native desktop Ajustes redesign: a larger two-pane window (940x660, shrinks to fit small windows) with a page list (Perfil, Áudio, Atualizações, Sobre), a title and one-line description per page, settings as labelled rows instead of a cramped stack, device pickers at a readable width, and an "Atualizações" page with a horizon line and sun that moves while checking, fills while downloading and rests when ready. The gear in the sidebar shows a green dot while an update waits and opens straight to that page. Fixes the old window's cramped height, mixed "Headset" wording (now "Saída de áudio") and misaligned rows.
- New `ts6-capture` crate: captures a monitor with Windows Graphics Capture, scales and converts it to NV12 on the GPU, and encodes it with a hardware Media Foundation H.264 encoder into Annex-B units (low latency, no B-frames, keyframes carry SPS/PPS, a full consumer queue drops a unit and forces the next keyframe). Verified on one machine end to end into the `ts6-stream` publisher and a loopback viewer (`cargo test -p ts6-capture --test screen_to_viewer -- --ignored`). Limits: hardware encoders only, primary or indexed monitor only, a perfectly still screen produces no new units, not yet connected to the TeamSpeak session or tested against the official client.
- New `ts6-stream` crate: native WebRTC publisher and viewer that speak TeamSpeak 6's `streamsignaling` JSON (answer, ICE candidates). Proven on loopback with a synthetic H.264 source (RTP crosses real UDP); not yet connected to the TeamSpeak session, to a screen capture or to an encoder, and not yet tested against the official client.
- **Work in progress, not working yet:** watching screen streams in the native desktop. Participants who share their screen show "AO VIVO" and can be clicked ("Assistir"); the bridge negotiates the stream over TS6 signaling and a webrtc-rs viewer decodes H.264 with Media Foundation into the stream view. Against the official TS6 client the connection does not complete yet (it ends with "rede bloqueada?"); findings and next steps are in `docs/persistent-chat-and-streaming-research.md`. Adds `webrtc`/`rtc` 0.21.1 and `windows` 0.62.2 to `ts6-bridge`, and the `ts6-cli stream-offer` diagnostic.
- Native desktop chat: drag files from Explorer onto the window to attach them; the paperclip sits left of the message field; the call area always leaves room for the chat at its current size; the connection popup shows the estimated voice delay again and the status bar's signal bars follow the ping color.
- Native desktop: the participant glow was removed and the grid picks the column count that gives the largest cards for the room; failed avatar downloads are retried after 30 seconds.
- Native desktop: only one Mirage runs per computer. A second launch restores and focuses the running window and exits, instead of attaching to the first window's bridge and sharing its session and identity. `--new-instance` opens an independent window ("Mirage (2)", up to 8 extra) with its own bridge port, profiles and TeamSpeak identity under `Mirage/slots/<n>`.
- Native desktop design pass: each participant glows in their own color behind the avatar (brighter while speaking); the connection popup is compact with right-aligned values; server rows select with a soft fill and bar instead of an outline, show their options button only when in use, and address redaction is quieter; the sidebar separates the live server from favorites and drops the duplicate add button; labels are sentence case and decimals use a comma (`2,0%`, `0,7 MB`).
- Native desktop: one sidebar for every screen. The connected server stays in a "Servidores" list with its channels folded under it, so the call no longer disappears on Inicio; the separate "Canais de voz" entry, the list/squares switch, the participant count and the three-dot menu are gone.
- Native desktop: the Convidar button copies a `ts3server://` link; the status bar is one button (connection, call time that resets per channel, ping graph, lost packets and percentage); chat rows align and no longer shift while hovered; channel chat is kept per server and channel on this computer and shown again after a restart (`profiles.json`, 200 messages per channel, removed with the server's history).
- Fix an inflated ping (80-100 ms instead of about 10 ms): replies were only read at the next 100 ms session wake-up, so the session now ticks every 10 ms. A vendored tsproto patch adds cumulative packet-loss counters (`client/patches/packet-loss-counts.patch`); `scripts/check_ping_latency.py` verifies the reported ping against a loopback server.
- Debug builds of the desktop client accept a scripted test plan (`MIRAGE_DEV_PLAN`, see `docs/DEVELOPMENT.md`) to drive and photograph the real window.
- CI: `build.yml` builds the Windows client (artifact on every run; a push to main refreshes the rolling `nightly` pre-release).
- Add channel chat attachments (photos, animated GIFs and files up to 5 MB) over classic channel file transfer with legacy BBCode references, `:shortcode:` emoji, cached `chat_fetch`, a distinct `upload_permission` refusal, and a two-bridge live check.
- CI: cache the pinned cargo-audit binary instead of compiling it every run; lint, test and audit the native capture probe; run harness unit tests.
- Let the native capture probe choose the encoder backend (hardware/software) and GPU (discrete, integrated, by index) with clean refusal of unsupported combinations.

- Add English onboarding, shared agent instructions, contribution and security policies, issue/PR templates, and CI/dependency monitoring.
- Translate UI messages and first-party fixtures; consolidate outdated architecture and historical verification notes.
- Restrict browser WebSocket access by Host/Origin and bound frame/message sizes.
- Remove credential fields from bridge command diagnostics; fail closed on invalid PTT bindings.
- Bound idle PTT gate shutdown and prevent overwriting an identity during creation.
- Replace personal script paths, sanitize upstream token-like examples, and repair the standalone probe's vendored dependency path.
- Record unresolved dependency advisories, historical privacy findings, and release prerequisites in `docs/AUDIT.md`.

- Keep the CLI tone sender polling network I/O during transmission; add a sender-correlated live progress regression to detect delivery deferred until transmission ends.

- Keep separate Opus decoder state per sender in CLI measurements, add a two-stream regression, and add live TS6 bridge control verification.

- Upgrade the vendored P-256/elliptic-curve stack to 0.14, resolve the crypto-bigint advisory in both lockfiles, and verify identity/crypto and live TS6 interoperability before the owner-authorized clean GitHub import.

- Coordinate Vite 8, React plugin 6, and TypeScript 7 updates with a regenerated compatible lockfile; upgrade tower-http to 0.7 and the SHA-pinned checkout/setup-node Actions to version 7.
