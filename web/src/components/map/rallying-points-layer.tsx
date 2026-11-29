"use client";

import type { ExpressionSpecification } from "maplibre-gl";
import { Layer, Source } from "react-map-gl/maplibre";
import {
  FREE_POINT_FILTER,
  MAP_FONT,
  mapColors,
  POINT_TEXT_FIELD,
  pointColors,
  pointRadius,
  STOP_FILTER,
  tilesUrl,
} from "./map-style";

export const RALLYING_POINTS_LAYER_ID = "rallying-points-circle";

const FREE_LABEL_MIN_ZOOM = 12;

const labelLayout = {
  "symbol-sort-key": [
    "-",
    0,
    ["coalesce", ["get", "city_population"], 0],
  ] as ExpressionSpecification,
  "text-field": POINT_TEXT_FIELD,
  "text-font": MAP_FONT,
  "text-size": 11,
  "text-offset": [0, 0.9] as [number, number],
  "text-anchor": "top" as const,
  "text-max-width": 8,
};

/**
 * Les points de ralliement actifs : les arrêts de liane ressortent, leur nom s'affiche en premier,
 * puis celui des points des communes les plus peuplées.
 */
export function RallyingPointsLayer() {
  const colors = mapColors();
  const halo = { "text-halo-color": colors.white, "text-halo-width": 1.5 };
  return (
    <Source
      id="rallying_points"
      type="vector"
      tiles={[tilesUrl("rallying_point_display")]}
      minzoom={8}
      maxzoom={14}
    >
      <Layer
        id={RALLYING_POINTS_LAYER_ID}
        type="circle"
        source-layer="rallying_point_display"
        minzoom={8}
        layout={{
          "circle-sort-key": ["coalesce", ["get", "liane_count"], 0],
        }}
        paint={{
          "circle-radius": [
            "interpolate",
            ["linear"],
            ["zoom"],
            8,
            pointRadius(0.5),
            14,
            pointRadius(),
          ],
          ...pointColors(),
        }}
      />
      <Layer
        id="rallying-points-label-free"
        type="symbol"
        source-layer="rallying_point_display"
        minzoom={FREE_LABEL_MIN_ZOOM}
        filter={FREE_POINT_FILTER}
        layout={labelLayout}
        paint={{ "text-color": colors.gris, ...halo }}
      />
      <Layer
        id="rallying-points-label-stop"
        type="symbol"
        source-layer="rallying_point_display"
        minzoom={9}
        filter={STOP_FILTER}
        layout={labelLayout}
        paint={{ "text-color": colors.encre, ...halo }}
      />
    </Source>
  );
}
