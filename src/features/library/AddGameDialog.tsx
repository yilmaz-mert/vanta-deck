import { FileSearch } from "lucide-react";
import { type FormEvent, useState } from "react";
import { mutateGame } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { dialogs, ipc } from "@/lib/tauri";
import { useLibraryView } from "./library-view";

/** `C:\Games\Hollow_Knight\hollow_knight.exe` → `hollow knight` as a starting title. */
function titleFromExe(path: string): string {
  const file = path.split(/[\\/]/).pop() ?? "";
  return file.replace(/\.exe$/i, "").replace(/[_.]+/g, " ").trim();
}

/** Adds a single game from an .exe the user picks. */
export function AddGameDialog() {
  const setAddOpen = useLibraryView((s) => s.setAddOpen);
  const [exePath, setExePath] = useState("");
  const [title, setTitle] = useState("");
  const [saving, setSaving] = useState(false);

  const pickExe = async () => {
    const picked = await dialogs.pickExe("Oyunun başlatma dosyasını seç");
    if (!picked) return;
    setExePath(picked);
    if (!title.trim()) setTitle(titleFromExe(picked));
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!exePath) return;
    setSaving(true);
    const game = await mutateGame("Oyun eklenemedi", () => ipc.library.addManual(title, exePath));
    setSaving(false);
    if (!game) return;
    notify({ tone: "success", title: `${game.title} kütüphaneye eklendi` });
    setAddOpen(false);
    useUiStore.getState().openGame(game.id);
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !saving && setAddOpen(false)}>
      <DialogContent
        size="sm"
        title="Oyun ekle"
        description="Tek bir oyunu başlatma dosyasıyla ekle. Kapak görseli SteamGridDB anahtarın varsa otomatik gelir."
      >
        <form onSubmit={(e) => void submit(e)} className="contents">
          <DialogBody className="flex flex-col gap-4">
            <Field id="add-exe" label="Başlatma dosyası (.exe)">
              <div className="flex gap-2">
                <Input
                  id="add-exe"
                  readOnly
                  value={exePath}
                  placeholder="Dosya seçilmedi"
                  className="numeric text-[12px]"
                  onClick={() => void pickExe()}
                />
                <Button onClick={() => void pickExe()}>
                  <FileSearch />
                  Seç
                </Button>
              </div>
            </Field>
            <Field id="add-title" label="Oyun adı" hint="Boş bırakırsan dosya adından üretilir.">
              <Input id="add-title" value={title} onChange={(e) => setTitle(e.target.value)} maxLength={200} />
            </Field>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button onClick={() => setAddOpen(false)} disabled={saving}>
              Vazgeç
            </Button>
            <Button type="submit" variant="primary" disabled={!exePath || saving}>
              {saving ? <VantaLoader tone="mono" /> : null}
              Kütüphaneye ekle
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
