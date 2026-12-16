import {
  type Changed,
  CONTRACT,
  type Peer,
  type ToClient,
  type ToDocument,
} from "@documents/contract";
import { decodeFrame, encodeAssetRequest, encodeMessage } from "./frame";
import type { Status } from "./status";

const PLACE_EVERY = 100;

export interface Pipe {
  send(frame: Uint8Array): void;
  onMessage(handler: (frame: Uint8Array) => void): void;
}

interface Connection {
  pipe: Pipe;
  incoming: Promise<void>;
  sending: { encodingChange: boolean };
}

export interface Person {
  id: string;
  name: string;
  canEdit: boolean;
}

export type Sent = "none" | "taken" | "lost" | "refused" | "unknown";

export interface Editor {
  readonly needsSnapshot?: boolean;
  readonly status: Pick<Status, "away" | "closed" | "edited" | "joined" | "peers" | "saved">;
  load(snapshot: unknown, person: Person, sent: Sent): void;
  apply(changed: Changed, own: boolean): void;
  batch(): unknown | null;
  peers(peers: readonly Peer[]): void;
  closed(): void;
}

export class Client {
  private readonly id = crypto.randomUUID();
  private editor: Editor | undefined;
  private connection: Connection | undefined;
  private epoch = 0;
  private rev = 0;
  private lastSeq = 0;
  private waitingSeq: number | null = null;
  private joining = false;
  private canEdit = false;
  private refused = false;
  private readonly peers = new Map<string, Peer>();
  private readonly assets = new Map<string, Uint8Array>();
  private readonly assetWaiters = new Map<string, ((bytes?: Uint8Array) => void)[]>();
  private placeTimer: ReturnType<typeof setTimeout> | undefined;
  private nextPlace: { rev: number; body: ToDocumentBody } | undefined;
  private placeSentAt = Number.NEGATIVE_INFINITY;
  private readonly ready: () => void;

  constructor(ready: () => void = () => {}) {
    this.ready = ready;
  }

  use(editor: Editor): void {
    this.editor = editor;
  }

  attach(pipe: Pipe): void {
    this.detach();
    const connection = { pipe, incoming: Promise.resolve(), sending: { encodingChange: false } };
    this.connection = connection;
    this.joining = true;
    pipe.onMessage((frame) => {
      if (this.connection !== connection) return;
      connection.incoming = connection.incoming
        .then(() => this.receive(connection, frame))
        .catch(console.error);
    });
    this.join();
    for (const hash of this.assetWaiters.keys()) pipe.send(encodeAssetRequest(hash));
  }

  private join(): void {
    this.send({
      type: "join",
      contract: CONTRACT,
      client: this.id,
      epoch: this.epoch,
      rev: this.rev,
      fresh: this.lastSeq === 0 && this.waitingSeq === null,
    });
  }

  detach(): void {
    this.connection = undefined;
    this.cancelPlace();
    if (this.peers.size) {
      this.peers.clear();
      this.showPeers();
    }
  }

  private showPeers(): void {
    const peers = [...this.peers.values()];
    this.editor?.status.peers(peers);
    this.editor?.peers(peers);
  }

  private async send(message: ToDocument): Promise<void> {
    const connection = this.connection;
    if (!connection) return;
    const { sending } = connection;
    const change = message.type === "change";
    if (change) sending.encodingChange = true;
    try {
      const frame = await encodeMessage(message);
      if (this.connection?.sending !== sending) return;
      if (change) {
        this.waitingSeq = message.seq;
        this.lastSeq = message.seq;
      }
      connection.pipe.send(frame);
    } catch (error) {
      console.error(error);
    } finally {
      if (change) sending.encodingChange = false;
    }
  }

  private async receive(connection: Connection, frame: Uint8Array): Promise<void> {
    if (this.connection !== connection) return;
    const decoded = await decodeFrame(frame);
    if (this.connection !== connection) return;
    if (decoded.kind === "asset") {
      const waiters = this.assetWaiters.get(decoded.hash);
      if (!waiters) return;
      this.assets.set(decoded.hash, decoded.bytes);
      for (const waiter of waiters) waiter(decoded.bytes);
      this.assetWaiters.delete(decoded.hash);
      return;
    }
    this.handle(decoded.message);
  }

  private handle(message: ToClient): void {
    const editor = this.editor;
    switch (message.type) {
      case "joined": {
        // A missed-edits reply skips load(), which configures the editor's
        // tools and access. Reload only if those permissions changed.
        if (message.catchup.kind === "missed" && message.canEdit !== this.canEdit) {
          this.reload();
          break;
        }
        const sent = this.sentOf(message.seq);
        this.epoch = message.epoch;
        this.canEdit = message.canEdit;
        this.peers.clear();
        for (const peer of message.peers) this.peers.set(peer.id, peer);
        try {
          if (message.catchup.kind === "snapshot") {
            this.nextPlace = undefined;
            this.rev = message.rev;
            const person = { id: message.id, name: message.name, canEdit: message.canEdit };
            editor?.load(message.catchup.snapshot, person, sent);
          } else {
            for (const changed of message.catchup.changes) this.applied(changed);
          }
        } catch (error) {
          this.outOfStep();
          editor?.status.closed("failed");
          this.ready();
          throw error;
        }
        this.waitingSeq = null;
        this.lastSeq = message.seq ?? 0;
        this.refused = false;
        this.joining = false;
        editor?.status.joined(message.recovery);
        // A new pipe has no cursor. The host can map our last position from
        // its original revision through missed edits, but not a new snapshot.
        this.publishPlace();
        this.ready();
        this.pull();
        this.showPeers();
        break;
      }
      case "changed":
        if (this.joining) break;
        try {
          this.applied(message);
        } catch (error) {
          this.reload();
          throw error;
        }
        if (message.client !== this.id) editor?.status.edited(message.client);
        this.pull();
        break;
      case "refused":
        this.waitingSeq = null;
        if (message.reason === "invalid") {
          this.refused = true;
          this.reload();
        } else this.pull();
        break;
      case "saved":
        editor?.status.saved(message.waits);
        break;
      case "peer":
        this.peers.set(message.id, message);
        this.showPeers();
        break;
      case "left":
        this.peers.delete(message.id);
        this.showPeers();
        break;
      case "closed": {
        const opening = this.joining;
        this.detach();
        this.canEdit = false;
        this.outOfStep();
        editor?.status.closed(message.reason);
        editor?.closed();
        // The host can request an update instead of sending the first snapshot.
        if (opening) this.ready();
        break;
      }
      case "answer":
        break;
    }
  }

  private applied(changed: Changed): void {
    const own = changed.client === this.id;
    this.rev = changed.rev;
    this.editor?.apply(changed, own);
    if (own && changed.seq === this.waitingSeq) this.waitingSeq = null;
    if (own) this.lastSeq = Math.max(this.lastSeq, changed.seq);
  }

  private sentOf(seq: number | null): Sent {
    const waiting = this.waitingSeq;
    if (this.refused) return "refused";
    if (waiting === null) return "none";
    if (seq === null) return "unknown";
    if (seq >= waiting) return "taken";
    return seq === waiting - 1 ? "lost" : "unknown";
  }

  private outOfStep(): void {
    this.cancelPlace();
    // Reload keeps the same incoming pipe. A slow gzip must not mark a
    // change as sent or release a newer batch on the replacement snapshot.
    if (this.connection) this.connection.sending = { encodingChange: false };
    this.joining = true;
    this.epoch = 0;
    this.rev = 0;
  }

  private reload(): void {
    this.outOfStep();
    this.join();
  }

  pull(): void {
    if (this.joining || !this.connection) return;
    if (this.editor?.needsSnapshot) {
      this.reload();
      return;
    }
    if (!this.canEdit || this.waitingSeq !== null || this.connection.sending.encodingChange) return;
    const body = this.editor?.batch();
    if (body === null || body === undefined) return;
    this.send({
      type: "change",
      seq: this.lastSeq + 1,
      base: this.rev,
      body: body as ToDocumentBody,
    });
  }

  place(body: unknown): void {
    this.nextPlace = { rev: this.rev, body: body as ToDocumentBody };
    if (!this.connection || this.joining || this.placeTimer !== undefined) return;
    const wait = Math.max(0, this.placeSentAt + PLACE_EVERY - performance.now());
    this.placeTimer = setTimeout(() => {
      this.placeTimer = undefined;
      this.publishPlace();
    }, wait);
  }

  private cancelPlace(): void {
    clearTimeout(this.placeTimer);
    this.placeTimer = undefined;
  }

  private publishPlace(): void {
    if (!this.nextPlace || this.joining || !this.connection) return;
    this.placeSentAt = performance.now();
    this.send({ type: "place", ...this.nextPlace });
  }

  asset(hash: string): Promise<Uint8Array> {
    const known = this.assets.get(hash);
    if (known) return Promise.resolve(known);
    return new Promise((resolve, reject) => {
      const deliver = (bytes?: Uint8Array) => {
        if (bytes) resolve(bytes);
        else reject(new DOMException("Replaced document", "AbortError"));
      };
      const waiters = this.assetWaiters.get(hash);
      if (waiters) {
        waiters.push(deliver);
        return;
      }
      const request = encodeAssetRequest(hash);
      this.assetWaiters.set(hash, [deliver]);
      this.connection?.pipe.send(request);
    });
  }

  forgetAsset(hash: string): void {
    this.assets.delete(hash);
    for (const waiter of this.assetWaiters.get(hash) ?? []) waiter();
    this.assetWaiters.delete(hash);
  }

  heldAsset(hash: string): Uint8Array | undefined {
    return this.assets.get(hash);
  }
}

type ToDocumentBody = Extract<ToDocument, { type: "change" }>["body"];
