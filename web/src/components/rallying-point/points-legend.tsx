import type { ReactNode } from "react";
import { cn } from "@/components/utils";

const dotClass = "inline-block shrink-0 rounded-full border-2";
const bubbleClass =
  "flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-xs font-semibold text-white";
const rowClass = "flex flex-wrap items-center gap-x-3 gap-y-1";

function Entry({ sign, children }: { sign: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-center gap-1.5">
      {sign}
      {children}
    </li>
  );
}

export function PointsLegend() {
  return (
    <div className="flex flex-col gap-1 px-1 text-sm text-gris">
      <ul aria-label="Légende de la carte, vue de loin" className={rowClass}>
        <Entry
          sign={
            <span aria-hidden className={cn(bubbleClass, "bg-liane")}>
              3
            </span>
          }
        >
          Commune avec arrêt
        </Entry>
        <Entry
          sign={
            <span aria-hidden className={cn(bubbleClass, "bg-gris")}>
              2
            </span>
          }
        >
          Autre commune
        </Entry>
        <li>Zoomez ou touchez une commune pour en voir plus.</li>
      </ul>
      <ul aria-label="Légende de la carte, vue de près" className={rowClass}>
        <Entry
          sign={
            <span
              aria-hidden
              className={cn(dotClass, "h-4 w-4 border-white bg-liane shadow")}
            />
          }
        >
          Arrêt d'une liane
        </Entry>
        <Entry
          sign={
            <span
              aria-hidden
              className={cn(dotClass, "h-3 w-3 border-white bg-gris shadow")}
            />
          }
        >
          Point libre
        </Entry>
        <Entry
          sign={
            <span
              aria-hidden
              className={cn(dotClass, "h-2.5 w-2.5 border-gris bg-bordure")}
            />
          }
        >
          Désactivé
        </Entry>
      </ul>
    </div>
  );
}
