import { colorOf } from "@documents/client";
import type { Peer } from "@documents/contract";
import type { Node as ProseNode } from "@tiptap/pm/model";
import { type EditorState, Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet, type EditorView } from "@tiptap/pm/view";
import { sendableSteps } from "prosemirror-collab";
import "./peers.css";

export { Waiting } from "./waiting";

interface Place {
  from: number;
  to: number;
}

function placeOf(body: unknown): Place | null {
  const place = body as Partial<Place> | null;
  if (typeof place?.from !== "number" || typeof place.to !== "number") return null;
  if (
    !Number.isSafeInteger(place.from) ||
    !Number.isSafeInteger(place.to) ||
    place.from < 0 ||
    place.to < place.from
  )
    return null;
  return { from: place.from, to: place.to };
}

export function shownPlace(state: EditorState, place: Place): Place {
  let { from, to } = place;
  for (const step of sendableSteps(state)?.steps ?? []) {
    const map = step.getMap();
    from = map.map(from, 1);
    to = map.map(to, 1);
  }
  const size = state.doc.content.size;
  from = Math.max(0, Math.min(from, size));
  return { from, to: Math.min(Math.max(from, to), size) };
}

interface Shown extends Place {
  peer: Peer;
  color: string;
}

interface Peers {
  shown: readonly Shown[];
  marks: DecorationSet;
}

const peerKey = new PluginKey<Peers>("peers");

function caretFor(name: string, color: string): HTMLElement {
  const caret = document.createElement("span");
  caret.className = "peer-caret";
  caret.style.color = color;
  caret.setAttribute("aria-hidden", "true");
  const label = caret.appendChild(document.createElement("span"));
  label.textContent = name;
  label.style.background = color;
  return caret;
}

function peerMarks(doc: ProseNode, shown: readonly Shown[]): DecorationSet {
  const decorations: Decoration[] = [];
  for (const { peer, from, to, color } of shown) {
    if (to > from) {
      decorations.push(Decoration.inline(from, to, { style: `background:${color}33` }));
    }
    // A node already attached to a view forces a redraw. Let ProseMirror
    // keep the existing widget until its label or color actually changes.
    decorations.push(
      Decoration.widget(to, () => caretFor(peer.name, color), {
        side: 1,
        key: JSON.stringify([peer.id, peer.name, color]),
      }),
    );
  }
  return DecorationSet.create(doc, decorations);
}

export function peersPlugin(): Plugin<Peers> {
  return new Plugin<Peers>({
    key: peerKey,
    state: {
      init: () => ({ shown: [], marks: DecorationSet.empty }),
      apply(transaction, current, _old, state) {
        const peers = transaction.getMeta(peerKey) as readonly Peer[] | undefined;
        if (!peers && !transaction.docChanged) return current;
        const moved = transaction.docChanged
          ? current.shown.map((place) => ({
              ...place,
              from: transaction.mapping.map(place.from, 1),
              to: transaction.mapping.map(place.to, 1),
            }))
          : current.shown;
        const knownPlaces = peers ? new Map(moved.map((place) => [place.peer, place])) : undefined;
        const shown = peers
          ? peers.flatMap((peer) => {
              const known = knownPlaces?.get(peer);
              if (known) return [known];
              const place = placeOf(peer.place);
              return place
                ? [{ peer, color: colorOf(peer.person), ...shownPlace(state, place) }]
                : [];
            })
          : moved;
        return { shown, marks: peerMarks(state.doc, shown) };
      },
    },
    props: {
      decorations(state) {
        return peerKey.getState(state)?.marks;
      },
    },
  });
}

export function showPeers(view: EditorView, peers: readonly Peer[]): void {
  view.dispatch(view.state.tr.setMeta(peerKey, peers));
}
