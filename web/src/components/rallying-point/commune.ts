import type { AdminRallyingPoint } from "@/api/types";

export type Commune = {
  key: string;
  name: string;
  lat: number;
  lng: number;
  population: number;
  rank: number;
  hasStop: boolean;
  points: AdminRallyingPoint[];
};

/** Classes d'importance d'une commune, de la ville au village, selon sa population. */
export const COMMUNE_RANKS = [
  { minPopulation: 10_000, radius: 16, labelMinZoom: 0 },
  { minPopulation: 2_000, radius: 12, labelMinZoom: 0 },
  { minPopulation: 500, radius: 9, labelMinZoom: 8 },
  { minPopulation: 0, radius: 6, labelMinZoom: 9 },
];

export const isStop = (point: AdminRallyingPoint) =>
  point.is_active && point.active_liane_count > 0;

const communeKey = (point: AdminRallyingPoint) =>
  point.city === "" ? point.id : `${point.zip_code} ${point.city}`;

const rankOf = (population: number) =>
  COMMUNE_RANKS.findIndex((rank) => population >= rank.minPopulation);

const mean = (values: number[]) =>
  values.reduce((sum, value) => sum + value, 0) / values.length;

function toCommune(key: string, points: AdminRallyingPoint[]): Commune {
  const anchor = points.find((point) => point.kind === "TownHall");
  const population = Math.max(
    ...points.map((point) => point.city_population ?? 0),
  );
  return {
    key,
    name: points[0].city || points[0].label,
    lat: anchor?.lat ?? mean(points.map((point) => point.lat)),
    lng: anchor?.lng ?? mean(points.map((point) => point.lng)),
    population,
    rank: rankOf(population),
    hasStop: points.some(isStop),
    points,
  };
}

/** Regroupe les points par commune. Un point sans commune forme un groupe à lui seul. */
export function groupByCommune(points: AdminRallyingPoint[]): Commune[] {
  const groups = new Map<string, AdminRallyingPoint[]>();
  for (const point of points) {
    const key = communeKey(point);
    groups.set(key, [...(groups.get(key) ?? []), point]);
  }
  return [...groups].map(([key, members]) => toCommune(key, members));
}
