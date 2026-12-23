/** The Steam accounts in Settings, as pure rules. No components, no IPC. */
import type { SteamAccount } from "@/lib/tauri";

/** What stands beside each switch. Two accounts may show one name: the later one gets a number. */
export function accountLabels(accounts: ReadonlyArray<Pick<SteamAccount, "name">>, unnamed: string): string[] {
  const taken = new Set<string>();
  return accounts.map(({ name }) => {
    const plain = name ?? unnamed;
    let label = plain;
    for (let n = 2; taken.has(label); n++) label = `${plain} (${n})`;
    taken.add(label);
    return label;
  });
}

/** The accounts that count after one of them was switched. */
export function pickedAfter(accounts: readonly SteamAccount[], id: number, counted: boolean): number[] {
  return accounts.filter((a) => (a.id === id ? counted : a.counted)).map((a) => a.id);
}
