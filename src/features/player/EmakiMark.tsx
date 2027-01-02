import emaki from "@/assets/emaki.png";

/** The player's own icon, from `emaki.ico`; its name always stands beside it. The file is three times as large as it is drawn. */
export function EmakiMark() {
  return <img src={emaki} alt="" width={40} height={40} draggable={false} className="size-10 shrink-0" />;
}
