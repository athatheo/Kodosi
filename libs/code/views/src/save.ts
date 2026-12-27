import type { Draft, Source } from "./bridge";

// The worker pins a version to checkout, path, format and bytes. Only the
// suffix after the dot is the file identity, which an atomic rename changes.
export function sameVersion(a: string, b: string) {
  return a !== "" && a.split(".", 1)[0] === b.split(".", 1)[0];
}

export function sameDraft(saved: Draft, live: Draft | undefined, root: string) {
  return (
    saved.root === root &&
    live?.root === root &&
    live.path === saved.path &&
    saved.version === live.version
  );
}

// A lost acknowledgement and an unsent Save can look identical. Read once
// and never substitute a newer version for the draft's original precondition.
export function reconcile(saved: Draft, displayed: Source, disk: Source) {
  if (disk.committing) throw Error("committing");
  if (disk.text === saved.text) return disk;
  if (
    !disk.editable ||
    !sameVersion(saved.version, displayed.version) ||
    !sameVersion(saved.version, disk.version)
  )
    throw Error("changed");
  return undefined;
}
