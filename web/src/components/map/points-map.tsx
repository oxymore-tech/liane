"use client";

import type { ExpressionSpecification } from "maplibre-gl";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  Layer,
  type MapEvent,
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
  BUBBLE_BASE_RADIUS,
  type BubbleTone,
  bubbleImage,
  provideBubbleImages,
} from "./commune-bubble";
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

const STOP_COMMUNE_LAYER_ID = "points-map-commune-stop";
const OTHER_COMMUNE_LAYER_IDS = COMMUNE_RANKS.map(
  (_, rank) => `points-map-commune-${rank}`,
);
const COMMUNE_LAYER_IDS = [STOP_COMMUNE_LAYER_ID, ...OTHER_COMMUNE_LAYER_IDS];
const POINTS_LAYER_ID = "points-map-point";
const INTERACTIVE_LAYER_IDS = [...COMMUNE_LAYER_IDS, POINTS_LAYER_ID];
/** En dessous, une bulle par commune ; à partir de là, les points eux-mêmes. Jamais les deux. */
const POINTS_MIN_ZOOM = 12;
const COMMUNE_FOCUS_MAX_ZOOM = 14;
const FAR_ZOOM = 7;
const NEAR_ZOOM = 10;
const FAR_SCALE = 0.6;
const STOP_MIN_RADIUS = 7;
const OTHER_MIN_RADIUS = 9;
const NAME_GAP_EMS = 0.6;

/** Une grandeur de la bulle, réduite vue de loin pour que les bulles ne s'empilent pas. */
const zoomScaled = (
  property: string,
  factor = 1,
  base = 0,
): ExpressionSpecification => [
  "interpolate",
  ["linear"],
  ["zoom"],
  FAR_ZOOM,
  ["+", base, ["*", ["get", property], factor * FAR_SCALE]],
  NEAR_ZOOM,
  ["+", base, ["*", ["get", property], factor]],
];

const NAME_ANCHORS = [
  "top" as const,
  "bottom" as const,
  "left" as const,
  "right" as const,
  "top-left" as const,
  "top-right" as const,
  "bottom-left" as const,
  "bottom-right" as const,
];

const nameSize = (rank: number) => (rank === 0 ? 14 : 12);

const HAS_STOP: ExpressionSpecification = ["get", "has_stop"];
const BUBBLE_SIZE = zoomScaled("radius", 1 / BUBBLE_BASE_RADIUS);
const BY_IMPORTANCE: ExpressionSpecification = ["-", 0, ["get", "priority"]];

const bubbleRadius = (commune: Commune) => {
  const radius = COMMUNE_RANKS[commune.rank].radius;
  if (!commune.hasStop) {
    return radius;
  }
  return Math.max(
    radius,
    commune.points.length > 1 ? OTHER_MIN_RADIUS : STOP_MIN_RADIUS,
  );
};

const bubbleTone = (commune: Commune, radius: number): BubbleTone => {
  if (commune.hasStop) {
    return "Stop";
  }
  return radius < OTHER_MIN_RADIUS ? "Minor" : "Other";
};

const communeFeature = (commune: Commune) => {
  const radius = bubbleRadius(commune);
  const size = nameSize(commune.rank);
  return {
    type: "Feature" as const,
    properties: {
      key: commune.key,
      name: commune.name,
      bubble: bubbleImage(bubbleTone(commune, radius), commune.points.length),
      radius,
      rank: commune.rank,
      name_size: size,
      name_offset: radius / size,
      has_stop: commune.hasStop,
      priority: commune.population,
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

const nameLayout = {
  "text-font": MAP_FONT,
  "text-size": ["get", "name_size"] as ExpressionSpecification,
  "text-padding": 1,
  "text-max-width": 8,
  "text-variable-anchor": NAME_ANCHORS,
  "text-justify": "auto" as const,
  "text-radial-offset": zoomScaled("name_offset", 1, NAME_GAP_EMS),
  "symbol-sort-key": BY_IMPORTANCE,
};

const labelLayout = {
  "text-font": MAP_FONT,
  "text-size": 11,
  "text-anchor": "top" as const,
  "text-max-width": 8,
};

/**
 * Carte des points trouvés, cadrée sur eux. Vue de loin, une bulle pleine par commune, avec son
 * nombre de points : plus la commune est peuplée, plus sa bulle est grosse ; verte si elle a un
 * arrêt de liane. Quand la place manque, les communes avec arrêt passent d'abord, puis les plus
 * peuplées : les autres réapparaissent en zoomant. Toucher une commune zoome sur ses points.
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

  const onLoad = (event: MapEvent) => {
    provideBubbleImages(event.target);
    setLoaded(true);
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
      interactiveLayerIds={INTERACTIVE_LAYER_IDS}
      onClick={onClick}
      onLoad={onLoad}
      onMouseEnter={() => setOverPoint(true)}
      onMouseLeave={() => setOverPoint(false)}
      cursor={overPoint ? "pointer" : "grab"}
    >
      <NavigationControl position="top-right" showCompass={false} />
      <PlaceNamesLayer except={communes.map((commune) => commune.name)} />
      {loaded && (
        <Source id="points-map-commune" type="geojson" data={communeData}>
          {COMMUNE_RANKS.map((rank, index) => ({ rank, index }))
            .reverse()
            .map(({ rank, index }) => (
              <Layer
                key={index}
                id={OTHER_COMMUNE_LAYER_IDS[index]}
                type="symbol"
                maxzoom={POINTS_MIN_ZOOM}
                filter={[
                  "all",
                  ["!", HAS_STOP],
                  ["==", ["get", "rank"], index],
                ]}
                layout={{
                  ...nameLayout,
                  "icon-image": ["get", "bubble"],
                  "icon-size": BUBBLE_SIZE,
                  "icon-padding": 0,
                  "text-field": [
                    "step",
                    ["zoom"],
                    "",
                    rank.nameMinZoom,
                    ["get", "name"],
                  ],
                  "text-optional": true,
                }}
                paint={{ "text-color": colors.encre, ...halo }}
              />
            ))}
          <Layer
            id={STOP_COMMUNE_LAYER_ID}
            type="symbol"
            maxzoom={POINTS_MIN_ZOOM}
            filter={HAS_STOP}
            layout={{
              ...nameLayout,
              "icon-image": ["get", "bubble"],
              "icon-size": BUBBLE_SIZE,
              "icon-padding": 0,
              "text-field": ["get", "name"],
              "text-optional": true,
            }}
            paint={{ "text-color": colors.liane, ...halo }}
          />
        </Source>
      )}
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
