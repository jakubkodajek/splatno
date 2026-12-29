// Links to one section of Settings.

import { router, type SettingsSection } from "./router.svelte";

/** Brings the section into view and moves the keyboard focus to its heading,
 *  so Tab continues inside it. False if it is not on the screen. */
export function revealSection(section: SettingsSection): boolean {
  const heading = document.getElementById(`settings-${section}-title`);
  if (!heading) return false;
  document.getElementById(`settings-${section}`)?.scrollIntoView();
  heading.focus({ preventScroll: true });
  return true;
}

/** Opens Settings at the section. When Settings is open already it only
 *  scrolls, so what was typed there and not saved stays. */
export function openSection(section: SettingsSection): void {
  if (router.route.name === "settings" && revealSection(section)) return;
  router.go({ name: "settings", section });
}
