"use client";

import type { ExpressionSpecification } from "maplibre-gl";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  Layer,
  Map as MapGL,
  type MapLayerMouseEvent,
  type MapRef,
  NavigationControl,
  Source,
} from "react-map-gl/maplibre";
import "maplibre-gl/dist/maplibre-gl.css";
import type { AdminRallyingPoint } from "@/api/types";
import {
  COMMUNE_RANKS,
  type Commune,
  groupByCommune,
} from "@/components/rallying-point/commune";
import {
  boundsOf,
  DEFAULT_VIEW,
  MAP_FONT,
  mapColors,
  mapStyle,
  POINT_TEXT_FIELD,
  pointColors,
  pointRadius,
  STOP_FILTER,
} from "./map-style";
import { PlaceNamesLayer } from "./place-names-layer";

const COMMUNES_LAYER_ID = "points-map-commune";
const POINTS_LAYER_ID = "points-map-point";
/** En dessous, une bulle par commune ; à partir de là, les points eux-mêmes. Jamais les deux. */
const POINTS_MIN_ZOOM = 12;
const COMMUNE_FOCUS_MAX_ZOOM = 14;
const STOP_PRIORITY = 100_000_000;

const HAS_STOP: ExpressionSpecification = ["get", "has_stop"];
// Vues de loin, les bulles rétrécissent pour ne pas s'empiler.
const COMMUNE_RADIUS: ExpressionSpecification = [
  "interpolate",
  ["linear"],
  ["zoom"],
  7,
  ["*", ["get", "radius"], 0.25],
  POINTS_MIN_ZOOM,
  ["get", "radius"],
];
const COMMUNE_STROKE_WIDTH: ExpressionSpecification = [
  "interpolate",
  ["linear"],
  ["zoom"],
  7,
  1,
  POINTS_MIN_ZOOM,
  2,
];
const COMMUNE_TEXT_FIELD: ExpressionSpecification = [
  "case",
  ["==", ["get", "detail"], ""],
  ["get", "name"],
  [
    "format",
    ["get", "name"],
    {},
    "\n",
    {},
    ["get", "detail"],
    { "font-scale": 0.85 },
  ],
];

const labelSize = (rank: number) => (rank === 0 ? 13 : 11);

const pointsLabel = (count: number) => (count > 1 ? `${count} points` : "");

const communeFeature = (commune: Commune) => {
  const radius = COMMUNE_RANKS[commune.rank].radius;
  const labelRank = commune.hasStop ? 0 : commune.rank;
  return {
    type: "Feature" as const,
    properties: {
      key: commune.key,
      name: commune.name,
      detail: pointsLabel(commune.points.length),
      radius,
      label_rank: labelRank,
      label_offset: 0.3 + radius / labelSize(labelRank),
      has_stop: commune.hasStop,
      priority: commune.population + (commune.hasStop ? STOP_PRIORITY : 0),
    },
    geometry: {
      type: "Point" as const,
      coordinates: [commune.lng, commune.lat],
    },
  };
};

const communeFeatures = (communes: Commune[]) => ({
  type: "FeatureCollection" as const,
  features: communes.map(communeFeature),
});

const pointFeatures = (points: AdminRallyingPoint[]) => ({
  type: "FeatureCollection" as const,
  features: points.map((point) => ({
    type: "Feature" as const,
    properties: {
      id: point.id,
      label: point.label,
      city: point.city,
      is_active: point.is_active,
      liane_count: point.active_liane_count,
    },
    geometry: {
      type: "Point" as const,
      coordinates: [point.lng, point.lat],
    },
  })),
});

const labelLayout = {
  "text-font": MAP_FONT,
  "text-size": 11,
  "text-anchor": "top" as const,
  "text-max-width": 8,
};

/**
 * Carte des points trouvés, cadrée sur eux. Vue de loin, une bulle par commune : plus la commune est
 * peuplée, plus sa bulle est grosse et plus tôt son nom s'affiche ; une commune qui a un arrêt de liane
 * est verte et toujours nommée. Toucher une commune zoome sur ses points.
 */
export default function PointsMap({
  points,
  onSelect,
}: {
  points: AdminRallyingPoint[];
  onSelect: (id: string) => void;
}) {
  const mapRef = useRef<MapRef>(null);
  const [loaded, setLoaded] = useState(false);
  const [overPoint, setOverPoint] = useState(false);
  const style = useMemo(() => mapStyle("Detailed"), []);
  const colors = mapColors();
  const halo = { "text-halo-color": colors.white, "text-halo-width": 1.5 };

  const communes = useMemo(() => groupByCommune(points), [points]);
  const communeData = useMemo(() => communeFeatures(communes), [communes]);
  const pointData = useMemo(() => pointFeatures(points), [points]);

  useEffect(() => {
    const bounds = boundsOf(points);
    if (!loaded || !bounds) return;
    mapRef.current?.fitBounds(bounds, {
      padding: 48,
      maxZoom: 13,
      duration: 0,
    });
  }, [loaded, points]);

  const zoomOnCommune = (key: string) => {
    const commune = communes.find((candidate) => candidate.key === key);
    const bounds = boundsOf(commune?.points ?? []);
    const camera =
      bounds &&
      mapRef.current?.cameraForBounds(bounds, {
        padding: 64,
        maxZoom: COMMUNE_FOCUS_MAX_ZOOM,
      });
    if (!camera) return;
    mapRef.current?.easeTo({
      ...camera,
      zoom: Math.max(camera.zoom ?? 0, POINTS_MIN_ZOOM + 0.5),
    });
  };

  const onClick = (event: MapLayerMouseEvent) => {
    const properties = event.features?.[0]?.properties;
    if (!properties) return;
    if (properties.id) {
      onSelect(properties.id);
      return;
    }
    zoomOnCommune(properties.key);
  };

  return (
    <MapGL
      ref={mapRef}
      initialViewState={DEFAULT_VIEW}
      mapStyle={style}
      attributionControl={false}
      interactiveLayerIds={[COMMUNES_LAYER_ID, POINTS_LAYER_ID]}
      onClick={onClick}
      onLoad={() => setLoaded(true)}
      onMouseEnter={() => setOverPoint(true)}
      onMouseLeave={() => setOverPoint(false)}
      cursor={overPoint ? "pointer" : "grab"}
    >
      <NavigationControl position="top-right" showCompass={false} />
      <PlaceNamesLayer except={communes.map((commune) => commune.name)} />
      <Source id="points-map-commune" type="geojson" data={communeData}>
        <Layer
          id={COMMUNES_LAYER_ID}
          type="circle"
          maxzoom={POINTS_MIN_ZOOM}
          layout={{ "circle-sort-key": ["get", "priority"] }}
          paint={{
            "circle-radius": COMMUNE_RADIUS,
            "circle-color": ["case", HAS_STOP, colors.pale, colors.white],
            "circle-stroke-width": COMMUNE_STROKE_WIDTH,
            "circle-stroke-color": [
              "case",
              HAS_STOP,
              colors.liane,
              colors.gris,
            ],
          }}
        />
        {COMMUNE_RANKS.map((rank, index) => ({ rank, index }))
          .reverse()
          .map(({ rank, index }) => (
            <Layer
              key={index}
              id={`points-map-commune-label-${index}`}
              type="symbol"
              minzoom={rank.labelMinZoom}
              maxzoom={POINTS_MIN_ZOOM}
              filter={["==", ["get", "label_rank"], index]}
              layout={{
                ...labelLayout,
                "text-field": COMMUNE_TEXT_FIELD,
                "text-size": labelSize(index),
                "text-variable-anchor": ["top"],
                "text-radial-offset": ["get", "label_offset"],
                "symbol-sort-key": ["-", 0, ["get", "priority"]],
              }}
              paint={{
                "text-color": ["case", HAS_STOP, colors.encre, colors.gris],
                ...halo,
              }}
            />
          ))}
      </Source>
      <Source id="points-map-point" type="geojson" data={pointData}>
        <Layer
          id={POINTS_LAYER_ID}
          type="circle"
          minzoom={POINTS_MIN_ZOOM}
          layout={{
            "circle-sort-key": ["coalesce", ["get", "liane_count"], 0],
          }}
          paint={{ "circle-radius": pointRadius(), ...pointColors() }}
        />
        <Layer
          id="points-map-point-label"
          type="symbol"
          minzoom={POINTS_MIN_ZOOM}
          layout={{
            ...labelLayout,
            "text-field": POINT_TEXT_FIELD,
            "text-offset": [0, 1],
            "symbol-sort-key": ["case", STOP_FILTER, 0, 1],
          }}
          paint={{
            "text-color": ["case", STOP_FILTER, colors.encre, colors.gris],
            ...halo,
          }}
        />
      </Source>
    </MapGL>
  );
}
