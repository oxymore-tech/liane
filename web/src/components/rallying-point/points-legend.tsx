import type { ReactNode } from "react";
import { cn } from "@/components/utils";

const dotClass = "inline-block shrink-0 rounded-full border-2";
const rowClass = "flex flex-wrap items-center gap-x-4 gap-y-1";

function Entry({ sign, children }: { sign: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-center gap-2">
      {sign}
      {children}
    </li>
  );
}

/**
 * Ce que veulent dire les ronds de la carte des points, dans les mêmes tailles et couleurs : un
 * anneau pour une commune vue de loin, un rond plein pour un point vu de près.
 */
export function PointsLegend() {
  return (
    <div className="flex flex-col gap-1 px-1 text-sm text-gris">
      <ul aria-label="Légende de la carte, vue de loin" className={rowClass}>
        <Entry
          sign={
            <span
              aria-hidden
              className={cn(dotClass, "h-5 w-5 border-liane bg-pale")}
            />
          }
        >
          Commune avec un arrêt de liane
        </Entry>
        <Entry
          sign={
            <span
              aria-hidden
              className={cn(dotClass, "h-4 w-4 border-gris bg-white")}
            />
          }
        >
          Autre commune
        </Entry>
      </ul>
      <p>
        Plus la commune est peuplée, plus son rond est gros. Touchez une commune
        pour voir ses points.
      </p>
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
