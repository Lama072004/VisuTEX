/** Wörter in der Statuszeile: Klick setzt ein Ziel; zeigt Stand und heutigen Zuwachs. */
import { useEffect, useState } from "react";
import { useDialogs } from "../components/Dialogs";
import { useT } from "../i18n";
import { dayOf, loadGoal, progress, saveGoal } from "./wordGoal";

export function WordCount({ words, document }: { words: number; document: string }) {
  const t = useT();
  const dialogs = useDialogs();
  const [revision, setRevision] = useState(0);
  const { state, today } = progress(loadGoal(document), words, dayOf(new Date()));
  useEffect(() => saveGoal(document, state), [document, state.goal, state.day, state.start, revision]);

  const edit = async () => {
    const values = await dialogs.form({
      title: t("Wortziel"),
      fields: [{ kind: "text", name: "goal", label: t("Zielwortzahl (leer: keins)"), value: state.goal ? String(state.goal) : "", pattern: /^\d{0,7}$/, patternMessage: t("Nur Ziffern") }],
    });
    if (!values) return;
    saveGoal(document, { ...state, goal: Number(values.goal) || 0 });
    setRevision((value) => value + 1);
  };

  return (
    <button type="button" className="status-words" onClick={() => void edit()} title={t("Wortziel festlegen")}>
      {words.toLocaleString()}
      {state.goal > 0 && ` / ${state.goal.toLocaleString()}`} {t("Wörter")}
      {today !== 0 && <small>{` (${today > 0 ? "+" : ""}${today.toLocaleString()} ${t("heute")})`}</small>}
      {state.goal > 0 && <span className="word-progress" aria-hidden="true" style={{ ["--done" as string]: `${Math.min(100, (words / state.goal) * 100)}%` }} />}
    </button>
  );
}
