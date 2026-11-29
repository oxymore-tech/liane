"use client";

import type { ExpressionSpecification, GeoJSONSource } from "maplibre-gl";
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
  boundsOf,
  DEFAULT_VIEW,
  MAP_FONT,
  mapColors,
  mapStyle,
  POINT_TEXT_FIELD,
  pointColors,
  pointRadius,
} from "./map-style";
import { PlaceNamesLayer } from "./place-names-layer";

const STOPS_SOURCE_ID = "points-map-stop";
const OTHERS_SOURCE_ID = "points-map-other";
const STOPS_LAYER_ID = "points-map-stop-circle";
const OTHERS_LAYER_ID = "points-map-other-circle";
const GROUPS_LAYER_ID = "points-map-group";
const GROUP_RADIUS_PIXELS = 40;
const GROUP_MAX_ZOOM = 12;
const OTHER_LABEL_MIN_ZOOM = 11;

const IS_GROUP: ExpressionSpecification = ["has", "point_count"];
const IS_POINT: ExpressionSpecification = ["!", IS_GROUP];

const isStop = (point: AdminRallyingPoint) =>
  point.is_active && point.active_liane_count > 0;

const toFeatures = (points: AdminRallyingPoint[]) => ({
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
  "text-field": POINT_TEXT_FIELD,
  "text-font": MAP_FONT,
  "text-size": 11,
  "text-offset": [0, 1] as [number, number],
  "text-anchor": "top" as const,
  "text-max-width": 8,
};

/**
 * Carte des points trouvés, cadrée sur eux. Les arrêts de liane restent toujours visibles, avec leur
 * nom. Les autres points proches sont regroupés en une bulle qui porte leur nombre ; la toucher
 * zoome dessus.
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

  const stops = useMemo(() => toFeatures(points.filter(isStop)), [points]);
  const others = useMemo(
    () => toFeatures(points.filter((point) => !isStop(point))),
    [points],
  );

  useEffect(() => {
    const bounds = boundsOf(points);
    if (!loaded || !bounds) return;
    mapRef.current?.fitBounds(bounds, {
      padding: 48,
      maxZoom: 13,
      duration: 0,
    });
  }, [loaded, points]);

  const zoomOnGroup = async (groupId: number, center: [number, number]) => {
    const source = mapRef.current?.getSource<GeoJSONSource>(OTHERS_SOURCE_ID);
    if (!source) return;
    const zoom = await source.getClusterExpansionZoom(groupId);
    mapRef.current?.easeTo({ center, zoom });
  };

  const onClick = (event: MapLayerMouseEvent) => {
    const feature = event.features?.[0];
    if (!feature) return;
    if (feature.properties.cluster_id === undefined) {
      onSelect(feature.properties.id);
      return;
    }
    if (feature.geometry.type !== "Point") return;
    const [lng, lat] = feature.geometry.coordinates;
    zoomOnGroup(feature.properties.cluster_id, [lng, lat]);
  };

  return (
    <MapGL
      ref={mapRef}
      initialViewState={DEFAULT_VIEW}
      mapStyle={style}
      attributionControl={false}
      interactiveLayerIds={[STOPS_LAYER_ID, OTHERS_LAYER_ID, GROUPS_LAYER_ID]}
      onClick={onClick}
      onLoad={() => setLoaded(true)}
      onMouseEnter={() => setOverPoint(true)}
      onMouseLeave={() => setOverPoint(false)}
      cursor={overPoint ? "pointer" : "grab"}
    >
      <NavigationControl position="top-right" showCompass={false} />
      <PlaceNamesLayer />
      <Source
        id={OTHERS_SOURCE_ID}
        type="geojson"
        data={others}
        cluster
        clusterRadius={GROUP_RADIUS_PIXELS}
        clusterMaxZoom={GROUP_MAX_ZOOM}
      >
        <Layer
          id={OTHERS_LAYER_ID}
          type="circle"
          filter={IS_POINT}
          paint={{ "circle-radius": pointRadius(), ...pointColors() }}
        />
        <Layer
          id="points-map-other-label"
          type="symbol"
          minzoom={OTHER_LABEL_MIN_ZOOM}
          filter={IS_POINT}
          layout={labelLayout}
          paint={{ "text-color": colors.gris, ...halo }}
        />
        <Layer
          id={GROUPS_LAYER_ID}
          type="circle"
          filter={IS_GROUP}
          paint={{
            "circle-radius": [
              "step",
              ["get", "point_count"],
              14,
              10,
              18,
              30,
              24,
            ],
            "circle-color": colors.pale,
            "circle-stroke-width": 2,
            "circle-stroke-color": colors.liane,
          }}
        />
        <Layer
          id="points-map-group-count"
          type="symbol"
          filter={IS_GROUP}
          layout={{
            "text-field": ["get", "point_count_abbreviated"],
            "text-font": MAP_FONT,
            "text-size": 13,
            "text-allow-overlap": true,
          }}
          paint={{ "text-color": colors.liane }}
        />
      </Source>
      <Source id={STOPS_SOURCE_ID} type="geojson" data={stops}>
        <Layer
          id={STOPS_LAYER_ID}
          type="circle"
          paint={{ "circle-radius": pointRadius(), ...pointColors() }}
        />
        <Layer
          id="points-map-stop-label"
          type="symbol"
          layout={labelLayout}
          paint={{ "text-color": colors.encre, ...halo }}
        />
      </Source>
    </MapGL>
  );
}
