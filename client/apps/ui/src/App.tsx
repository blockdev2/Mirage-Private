import { AudioPanel } from "./components/AudioPanel";
import { ChannelTree } from "./components/ChannelTree";
import { ChannelView } from "./components/ChannelView";
import { ConnectOverlay } from "./components/ConnectOverlay";
import { EventConsole } from "./components/EventConsole";
import { TitleBar } from "./components/TitleBar";
import { useBridge } from "./useBridge";
import { useRef } from "react";

export default function App() {
  const bridge = useBridge();
  const speaking = bridge.audio?.speaking ?? [];
  // A disconnected status carries no address, so the last one is kept.
  const last = useRef<{ address: string; nickname?: string } | null>(null);
  if (bridge.status.address) {
    last.current = {
      address: bridge.status.address,
      nickname: bridge.status.nickname ?? undefined,
    };
  }

  return (
    <div className="app">
      <TitleBar
        status={bridge.status}
        snapshot={bridge.snapshot}
        socket={bridge.socket}
        onDisconnect={() => bridge.send({ op: "disconnect" })}
        onReconnect={() =>
          bridge.send({ op: "connect", ...(last.current ?? { address: "127.0.0.1:9987" }) })
        }
      />

      <main className="body">
        {bridge.snapshot ? (
          <>
            <ChannelTree
              snapshot={bridge.snapshot}
              speaking={speaking}
              onJoin={(channelId) => bridge.send({ op: "join", channel: String(channelId) })}
            />
            <ChannelView
              key={`${bridge.status.session_id ?? ""}:${bridge.snapshot.clients.find((client) => client.is_self)?.channel_id}`}
              sessionId={bridge.status.session_id ?? ""}
              messages={bridge.chatMessages}
              result={bridge.chatResult}
              enabled={bridge.channelChat && bridge.socket === "open" && bridge.status.connected}
              send={bridge.send}
              snapshot={bridge.snapshot}
              speaking={speaking}
              pttBinding={bridge.audio?.ptt_binding ?? null}
            />
            <AudioPanel
              devices={bridge.devices}
              audio={bridge.audio}
              status={bridge.status}
              send={bridge.send}
            />
          </>
        ) : (
          <>
            <aside className="panel panel--channels">
              <div className="panel__head">
                <h2 className="panel__title">Channels</h2>
              </div>
              <p className="placeholder">Connect to a server to view channels.</p>
            </aside>
            <section className="panel panel--center">
              <p className="placeholder">
                No active session. The client uses the TeamSpeak 6 protocol over UDP (tested with beta13.1).
              </p>
            </section>
            <AudioPanel
              devices={bridge.devices}
              audio={bridge.audio}
              status={bridge.status}
              send={bridge.send}
            />
          </>
        )}
      </main>

      <EventConsole logs={bridge.logs} />

      {!bridge.status.connected && (
        <ConnectOverlay socket={bridge.socket} status={bridge.status} send={bridge.send} />
      )}
    </div>
  );
}
