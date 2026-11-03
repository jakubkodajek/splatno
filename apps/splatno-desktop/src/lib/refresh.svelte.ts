// A counter that screens watch to reload their data after a change made
// elsewhere (for example the approvals badge after approving).

let tick = $state(0);

export const refresh = {
  get tick(): number {
    return tick;
  },
  bump(): void {
    tick += 1;
  },
};
