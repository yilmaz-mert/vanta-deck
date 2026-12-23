/** In-app viewers for patch note media: a picture lightbox and a YouTube player. */
import { ChevronLeft, ChevronRight, Maximize2, Minimize2 } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

/** A YouTube video id and nothing else: it is put into a frame's address. */
const VIDEO_ID = /^[A-Za-z0-9_-]{11}$/;

export function Lightbox({
  images,
  start,
  title,
  onClose,
}: {
  images: readonly string[];
  start: number;
  title: string;
  onClose: () => void;
}) {
  const m = useT().library.media;
  const [index, setIndex] = useState(start);
  const [zoomed, setZoomed] = useState(false);
  const many = images.length > 1;

  const step = (by: number) => {
    setZoomed(false);
    setIndex((i) => (i + by + images.length) % images.length);
  };

  useEffect(() => {
    if (!many) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      step(e.key === "ArrowLeft" ? -1 : 1);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [many, images.length]);

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent size="xl" title={title} description={many ? <span className="tabular-nums">{m.counter(index + 1, images.length)}</span> : undefined}>
        <DialogBody className="flex flex-col gap-3">
          {/* Zoomed: the picture at its own size, scrolled. */}
          <div className={cn("h-[min(520px,calc(100vh-260px))] rounded-lg bg-canvas", zoomed ? "overflow-auto" : "overflow-hidden")}>
            <button
              type="button"
              onClick={() => setZoomed((z) => !z)}
              aria-label={zoomed ? m.fit : m.actualSize}
              className={cn(
                "block outline-none focus-visible:ring-2 focus-visible:ring-ring",
                zoomed ? "w-max cursor-zoom-out" : "size-full cursor-zoom-in",
              )}
            >
              <img
                key={images[index]}
                src={images[index]}
                alt=""
                referrerPolicy="no-referrer"
                className={zoomed ? "max-w-none" : "size-full object-contain"}
              />
            </button>
          </div>
          <div className="flex items-center justify-center gap-2">
            {many ? (
              <Button size="icon" variant="ghost" aria-label={m.previous} onClick={() => step(-1)}>
                <ChevronLeft />
              </Button>
            ) : null}
            <Button size="sm" variant="ghost" onClick={() => setZoomed((z) => !z)}>
              {zoomed ? <Minimize2 /> : <Maximize2 />}
              {zoomed ? m.fit : m.actual}
            </Button>
            {many ? (
              <Button size="icon" variant="ghost" aria-label={m.next} onClick={() => step(1)}>
                <ChevronRight />
              </Button>
            ) : null}
          </div>
        </DialogBody>
      </DialogContent>
    </Dialog>
  );
}

export function VideoModal({
  videoId,
  title,
  onClose,
}: {
  videoId: string;
  title: string;
  onClose: () => void;
}) {
  const m = useT().library.media;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent size="xl" title={title}>
        <DialogBody>
          {VIDEO_ID.test(videoId) ? (
            <iframe
              src={`https://www.youtube-nocookie.com/embed/${videoId}?autoplay=1&rel=0`}
              title={title}
              allow="autoplay; encrypted-media; fullscreen; picture-in-picture"
              sandbox="allow-scripts allow-same-origin allow-presentation"
              // YouTube refuses an embed that sends no referrer at all.
              referrerPolicy="strict-origin-when-cross-origin"
              className="aspect-video w-full rounded-lg border-0 bg-canvas"
            />
          ) : (
            <p className="text-[13px] text-muted-foreground">{m.videoUnavailable}</p>
          )}
        </DialogBody>
      </DialogContent>
    </Dialog>
  );
}
