"use client";

import { useQuery } from "@tanstack/react-query";
import dynamic from "next/dynamic";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { searchAdminRallyingPoints } from "@/api/rallying-points";
import type { AdminRallyingPoint } from "@/api/types";
import { useDebounce } from "@/components/hooks";
import { DEFAULT_VIEW } from "@/components/map/map-style";
import {
  kindLabel,
  lianeCountLabel,
  originLabel,
} from "@/components/rallying-point/labels";
import { PointsLegend } from "@/components/rallying-point/points-legend";
import {
  Button,
  buttonClass,
  Card,
  fieldClass,
  labelClass,
  mutedClass,
  Notice,
} from "@/components/ui";
import { cn } from "@/components/utils";

const PointsMap = dynamic(() => import("@/components/map/points-map"), {
  ssr: false,
});

const NEAR = { lat: DEFAULT_VIEW.latitude, lng: DEFAULT_VIEW.longitude };

const badgeClass = "rounded-full px-2 py-0.5 text-xs font-semibold";

export default function AdminPointsPage() {
  const router = useRouter();
  const mapFrame = useRef<HTMLDivElement>(null);
  const [search, setSearch] = useState("");
  const [submitted, setSubmitted] = useState<string | null>(null);
  const [highlighted, setHighlighted] = useState<AdminRallyingPoint[]>([]);
  const debouncedSearch = useDebounce(search.trim(), 300);
  const { data: points, isError } = useQuery({
    queryKey: ["admin-points", debouncedSearch],
    queryFn: () => searchAdminRallyingPoints(debouncedSearch, NEAR),
  });

  useEffect(() => {
    if (submitted === null || submitted !== debouncedSearch || !points) return;
    setHighlighted(points);
    setSubmitted(null);
  }, [submitted, debouncedSearch, points]);

  const showOnMap = (shown: AdminRallyingPoint[]) => {
    setHighlighted(shown);
    mapFrame.current?.scrollIntoView({ behavior: "smooth", block: "center" });
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (search.trim() === "") return;
    setSubmitted(search.trim());
  };

  return (
    <>
      <Link href="/admin/point/nouveau" className={buttonClass("primary")}>
        Ajouter un point
      </Link>
      <form onSubmit={submit} className="flex flex-col gap-1">
        <label className={labelClass}>
          Chercher un point
          <input
            type="search"
            enterKeyHint="search"
            className={fieldClass}
            value={search}
            placeholder="Nom du point ou de la commune"
            onChange={(event) => setSearch(event.target.value)}
          />
        </label>
        <p className={mutedClass}>
          Validez pour voir les résultats sur la carte.
        </p>
      </form>
      <div
        ref={mapFrame}
        className="h-72 overflow-hidden rounded-card border border-bordure lg:h-96"
      >
        <PointsMap
          highlighted={highlighted}
          onSelect={(id) => router.push(`/admin/point/${id}`)}
        />
      </div>
      <PointsLegend />
      {isError && <Notice>La recherche n'a pas fonctionné.</Notice>}
      {points?.length === 0 && <Card>Aucun point trouvé.</Card>}
      {points?.map((point) => (
        <Card
          key={point.id}
          className={cn(
            "flex flex-col gap-2",
            highlighted.length === 1 &&
              highlighted[0].id === point.id &&
              "border-mascotte",
          )}
        >
          <div className="flex items-start justify-between gap-2">
            <h2 className="font-bold">{point.label}</h2>
            <span
              className={`${badgeClass} shrink-0 ${
                point.is_active ? "bg-pale text-liane" : "bg-bordure text-gris"
              }`}
            >
              {point.is_active ? "Actif" : "Désactivé"}
            </span>
          </div>
          <p className="text-sm text-gris">
            {kindLabel(point.kind)}
            {(point.zip_code || point.city) &&
              ` · ${point.zip_code} ${point.city}`}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            {originLabel(point) && (
              <span className={`${badgeClass} bg-jaune-pale text-encre`}>
                {originLabel(point)}
              </span>
            )}
            <span className="text-sm text-gris">
              {point.lianes.length === 0
                ? "Aucune liane ne s'y arrête"
                : `Arrêt de ${lianeCountLabel(point.lianes.length)} : ${point.lianes.join(", ")}`}
            </span>
          </div>
          <div className="flex flex-wrap gap-2">
            <Link
              href={`/admin/point/${point.id}`}
              className={buttonClass("secondary")}
            >
              Modifier
            </Link>
            <Button variant="secondary" onClick={() => showOnMap([point])}>
              Voir sur la carte
            </Button>
          </div>
        </Card>
      ))}
    </>
  );
}
