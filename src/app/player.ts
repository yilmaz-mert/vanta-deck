/**
 * The film player as Rust reports it, and opening a film from anywhere: a
 * card, a notice, the list of a download's videos. The first film asks before
 * the player is downloaded (`PlayerSetupHost`). Read with selectors.
 */
import { useEffect, useState } from "react";
import { create } from "zustand";
import { getT } from "@/i18n";
import { type DownloadRef, type Episodes, errorMessage, events, IpcCallError, ipc, type PlayerNote, type PlayerSettings, type PlayerState } from "@/lib/tauri";
import { describeError } from "@/lib/error-text";
import { everyWhileVisible } from "@/lib/visible-interval";
import { type Notice, notify } from "./notices";

/** A video to open. Without `id` it is the one that is next in the download. */
export interface Wanted {
  download: DownloadRef;
  id?: string;
}

interface PlayerStore {
  /** `null` until read, and after that when it could not be. */
  state: PlayerState | null;
  /** It was asked: without an answer there is none to watch with. */
  known: boolean;
  /** Bumps when a film opens, stops or ends: what the lists say has changed. Not with every step of the download. */
  revision: number;
  /** On its way to the screen. */
  opening: Wanted | null;
  /** The question before the one-time download, and the film that opens after it. */
  asking: { film: Wanted } | null;
  installing: boolean;
  /** Whose videos are listed (`EpisodesDialog` on the Downloads page). */
  videosOf: VideosOf | null;
}

interface VideosOf {
  download: DownloadRef;
  name: string;
  /** Counts the openings: a new download may get the number of one that is gone. */
  opening: number;
}

export const usePlayer = create<PlayerStore>()(() => ({ state: null, known: false, revision: 0, opening: null, asking: null, installing: false, videosOf: null }));

/** There is a player to watch with, or one to download. */
export const useCanWatch = (): boolean => usePlayer((s) => s.state?.available === true);

/** As [`useCanWatch`], and `null` until it is known: where a button must not change its place, it waits. */
export const useWatching = (): boolean | null => usePlayer((s) => (s.known ? s.state?.available === true : null));

let openings = 0;
export const openVideos = (of: Omit<VideosOf, "opening">): void => usePlayer.setState({ videosOf: { ...of, opening: ++openings } });
export const closeVideos = (): void => usePlayer.setState({ videosOf: null });

/** Counts the states that came: an answer asked for before one is older than it. */
let came = 0;

function show(state: PlayerState): void {
  came += 1;
  usePlayer.setState((s) => {
    const [was, now] = [s.state?.playing ?? null, state.playing];
    const same = was?.id === now?.id && was?.paused === now?.paused && (s.state?.preparing ?? null) === state.preparing;
    return { state, known: true, revision: same ? s.revision : s.revision + 1 };
  });
}

let initialized = false;

/** Idempotent. */
export function ensurePlayer(): void {
  if (initialized) return;
  initialized = true;
  void events.onPlayerNote((note) => notify(noteNotice(note)));
  // An answer that is older than an event does not take its place.
  void events.onPlayerState(show).then(async () => {
    const before = came;
    try {
      const state = await ipc.player.state();
      if (came === before) show(state);
    } catch {
      // Without it a film's card opens its folder, as if there were no player.
      usePlayer.setState({ known: true });
    }
  });
}

/** One at a time: a second press while a film opens asks for nothing new. */
export async function watch(film: Wanted): Promise<void> {
  if (usePlayer.getState().opening !== null) return;
  usePlayer.setState({ opening: film });
  try {
    await ipc.player.play(film.download, film.id ?? null);
  } catch (e) {
    if (e instanceof IpcCallError && e.coded?.code === "player.setupNeeded") usePlayer.setState({ asking: { film } });
    else notify({ tone: "error", title: getT().player.notices.failed, message: errorMessage(e) });
  } finally {
    usePlayer.setState({ opening: null });
  }
}

/** A film somebody waited for can be watched, or one did not open after all. Also for what happened while the window slept. */
export function noteNotice(note: PlayerNote): Omit<Notice, "id"> {
  const m = getT();
  const n = m.player.notices;
  const film: Wanted = { download: { kind: "hash", id: note.infoHash }, id: note.id };
  // It plays by itself, so a game that runs holds it back.
  if (note.kind === "ready") return { tone: "success", title: n.canWatch(note.title), message: n.canWatchHint, kind: "other", subject: note.title, action: { label: m.player.watch, run: () => void watch(film) } };
  return { tone: "error", title: n.failedFor(note.title), message: describeError(note.problem.message, note.problem.code, m) };
}

/** "Tell me when it is ready", or no more. */
export async function callWhenReady(download: DownloadRef, id: string, on: boolean): Promise<void> {
  try {
    await ipc.player.call(download, id, on);
    usePlayer.setState((s) => ({ revision: s.revision + 1 }));
  } catch (e) {
    notify({ tone: "error", title: getT().player.notices.callFailed, message: errorMessage(e) });
  }
}

/** The question is left; a download that runs goes on, but nothing opens by itself after it. */
export const leaveSetup = (): void => usePlayer.setState({ asking: null });

export async function setUpPlayer(): Promise<void> {
  if (usePlayer.getState().installing) return;
  usePlayer.setState({ installing: true });
  try {
    await ipc.player.install();
  } catch (e) {
    // The open question says it itself.
    if (usePlayer.getState().asking === null) notify({ tone: "error", title: getT().player.notices.setupFailed, message: errorMessage(e) });
    return;
  } finally {
    usePlayer.setState({ installing: false });
  }
  const { asking } = usePlayer.getState();
  usePlayer.setState({ asking: null });
  if (asking) await watch(asking.film);
  else notify({ tone: "success", title: getT().player.setup.done, message: getT().player.setup.doneHint });
}

export async function changePlayer(settings: Partial<PlayerSettings>): Promise<void> {
  try {
    const before = came;
    const state = await ipc.player.setSettings(settings);
    if (came === before) show(state);
  } catch (e) {
    notify({ tone: "error", title: getT().player.notices.settingFailed, message: errorMessage(e) });
  }
}

/** The videos of a download and where one is in them; asked again when the player says something, with every new `fresh`, and every `ms`; not while `off`. */
export function useEpisodes(download: DownloadRef, { ms, fresh, off = false }: { ms?: number; fresh?: unknown; off?: boolean } = {}): { list: Episodes | null; failure: string | null } {
  const revision = usePlayer((s) => s.revision);
  const [shown, setShown] = useState<{ key: string; list: Episodes | null; failure: string | null }>({ key: "", list: null, failure: null });
  const key = `${download.kind}:${download.id}`;

  useEffect(() => {
    if (off) return;
    let gone = false;
    let asked = 0;
    const ask = async () => {
      const mine = ++asked;
      const answer = await ipc.player.episodes(download).then(
        (list) => ({ list, failure: null }),
        (e: unknown) => ({ list: null, failure: errorMessage(e) }),
      );
      // A list that was read stays when it cannot be read again.
      if (!gone && mine === asked) setShown((s) => ({ key, failure: answer.failure, list: answer.list ?? (s.key === key ? s.list : null) }));
    };
    void ask();
    const stop = ms === undefined ? undefined : everyWhileVisible(() => void ask(), ms);
    return () => {
      gone = true;
      stop?.();
    };
    // `key` stands for `download`, which is a new object with every render.
  }, [key, ms, fresh, off, revision]);

  return shown.key === key ? shown : { list: null, failure: null };
}
