import type { ExpressionSpecification, StyleSpecification } from "maplibre-gl";
import { MAPTILER_KEY, TILES_PATH } from "@/api/env";

export const MAP_FONT = ["Noto Sans Regular"];
export const HAS_BASEMAP = MAPTILER_KEY !== "";

/**
 * Étiquette d'un point de ralliement sur une carte, comme `PointName` : son nom, puis sa commune
 * en plus petit si le nom ne la contient pas déjà.
 */
export const POINT_TEXT_FIELD: ExpressionSpecification = [
  "case",
  [
    "any",
    ["==", ["get", "city"], ""],
    ["in", ["get", "city"], ["get", "label"]],
  ],
  ["get", "label"],
  [
    "format",
    ["get", "label"],
    {},
    "\n",
    {},
    ["get", "city"],
    { "font-scale": 0.85 },
  ],
];

type MapColors = {
  liane: string;
  pousse: string;
  pale: string;
  pierre: string;
  bordure: string;
  encre: string;
  gris: string;
  white: string;
  mascotte: string;
};

let colors: MapColors | null = null;

/** Les couleurs de la carte sont celles du thème (`@theme` de globals.css), lues une fois dans la page. */
export function mapColors(): MapColors {
  if (!colors) {
    const theme = getComputedStyle(document.documentElement);
    const color = (name: string) =>
      theme.getPropertyValue(`--color-${name}`).trim();
    colors = {
      liane: color("liane"),
      pousse: color("pousse"),
      pale: color("pale"),
      pierre: color("pierre"),
      bordure: color("bordure"),
      encre: color("encre"),
      gris: color("gris"),
      white: color("white"),
      mascotte: color("mascotte"),
    };
  }
  return colors;
}

export const DEFAULT_VIEW = { longitude: 3.5, latitude: 44.5, zoom: 8 };

/** Les tuiles passent par la réécriture `/tiles` de Next ; MapLibre exige une adresse absolue. */
export const tilesUrl = (source: string) =>
  `${window.location.origin}${TILES_PATH}/${source}/{z}/{x}/{y}`;

export type MapVariant = "Sober" | "Detailed";

const BASEMAPS: Record<MapVariant, string> = {
  Sober: "dataviz-light",
  Detailed: "streets-v2",
};

/**
 * Le fond sobre laisse ressortir les lianes ; le fond détaillé (routes, rues, bâtiments) sert à se
 * repérer pour chercher ou placer un point. Sans clé MapTiler, un fond neutre avec des polices
 * servies par l'application.
 */
export function mapStyle(
  variant: MapVariant = "Sober",
): string | StyleSpecification {
  if (HAS_BASEMAP) {
    return `https://api.maptiler.com/maps/${BASEMAPS[variant]}/style.json?key=${MAPTILER_KEY}`;
  }
  return {
    version: 8,
    glyphs: `${window.location.origin}/fonts/{fontstack}/{range}.pbf`,
    sources: {},
    layers: [
      {
        id: "background",
        type: "background",
        paint: { "background-color": mapColors().pierre },
      },
    ],
  };
}

export function boundsOf(
  points: { lat: number; lng: number }[],
): [[number, number], [number, number]] | null {
  if (points.length === 0) return null;
  const lngs = points.map((point) => point.lng);
  const lats = points.map((point) => point.lat);
  return [
    [Math.min(...lngs), Math.min(...lats)],
    [Math.max(...lngs), Math.max(...lats)],
  ];
}

const IS_STOP: ExpressionSpecification = [
  ">",
  ["coalesce", ["get", "liane_count"], 0],
  0,
];
const IS_INACTIVE: ExpressionSpecification = [
  "!",
  ["coalesce", ["get", "is_active"], true],
];

export const STOP_FILTER = IS_STOP;
export const FREE_POINT_FILTER: ExpressionSpecification = ["!", IS_STOP];

const POINT_RADII = { stop: 9, free: 6, inactive: 5 };

/** Rayon d'un point selon son importance : arrêt d'une liane, point libre, point désactivé. */
export const pointRadius = (scale = 1): ExpressionSpecification => [
  "case",
  IS_INACTIVE,
  POINT_RADII.inactive * scale,
  IS_STOP,
  POINT_RADII.stop * scale,
  POINT_RADII.free * scale,
];

/**
 * Un arrêt de liane est gros et vert, un point libre petit et gris, un point désactivé plus pâle.
 * Le contour blanc détache le point d'un fond de carte coloré.
 */
export function pointColors() {
  const colors = mapColors();
  return {
    "circle-color": [
      "case",
      IS_INACTIVE,
      colors.bordure,
      IS_STOP,
      colors.liane,
      colors.gris,
    ] as ExpressionSpecification,
    "circle-stroke-width": ["case", IS_STOP, 2, 1.5] as ExpressionSpecification,
    "circle-stroke-color": [
      "case",
      IS_INACTIVE,
      colors.gris,
      colors.white,
    ] as ExpressionSpecification,
  };
}
