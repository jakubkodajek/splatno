// Light, dark or follow the system. The choice is a per-machine display
// preference, so it lives in localStorage, not in the database. "system"
// leaves data-theme off <html>, and tokens.css follows prefers-color-scheme.

export type ThemeChoice = "system" | "light" | "dark";

const KEY = "splatno.theme";
const CHOICES: readonly ThemeChoice[] = ["system", "light", "dark"];

function stored(): ThemeChoice {
  try {
    const value = localStorage.getItem(KEY);
    return CHOICES.includes(value as ThemeChoice) ? (value as ThemeChoice) : "system";
  } catch {
    return "system";
  }
}

function apply(choice: ThemeChoice): void {
  const root = document.documentElement;
  if (choice === "system") root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", choice);
}

let current = $state<ThemeChoice>(stored());

export const theme = {
  choices: CHOICES,
  get choice(): ThemeChoice {
    return current;
  },
  set(choice: ThemeChoice): void {
    current = choice;
    apply(choice);
    try {
      localStorage.setItem(KEY, choice);
    } catch {
      // Storage can be unavailable; the choice then lasts until restart.
    }
  },
  /** Applies the stored choice; call once before the app mounts. */
  init(): void {
    apply(current);
  },
};
