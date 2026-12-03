const LEAST_ID = 256;
const ID_ROOM = 2 ** 30;

export function newId(taken: readonly string[], random: () => number = Math.random): string {
  for (;;) {
    const id = String(LEAST_ID + Math.floor(random() * (ID_ROOM - LEAST_ID)));
    if (!taken.includes(id)) return id;
  }
}
