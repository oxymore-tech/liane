import { api } from "./index";
import type {
  AdminCommune,
  AdminRallyingPoint,
  MapBounds,
  RallyingPointInput,
} from "./types";

const viewParams = (view: MapBounds) => ({
  lat: view.south,
  lng: view.west,
  lat2: view.north,
  lng2: view.east,
});

/** Points désactivés compris, les plus proches de `near` d'abord. */
export const searchAdminRallyingPoints = (
  search: string,
  near: { lat: number; lng: number },
) =>
  api.get<AdminRallyingPoint[]>("/rallying_point/admin", {
    params: { search, lat: near.lat, lng: near.lng, limit: 30 },
  });

/** Les communes qui ont un point dans la vue : celles avec arrêt d'abord, puis les plus peuplées. */
export const listAdminCommunes = (view: MapBounds) =>
  api.get<AdminCommune[]>("/rallying_point/admin/commune", {
    params: viewParams(view),
  });

/** Les points de la vue, désactivés compris. */
export const listAdminRallyingPointsIn = (view: MapBounds) =>
  api.get<AdminRallyingPoint[]>("/rallying_point/admin/bbox", {
    params: viewParams(view),
  });

export const getAdminRallyingPoint = (id: string) =>
  api.get<AdminRallyingPoint>(`/rallying_point/${id}`);

export const createRallyingPoint = (body: RallyingPointInput) =>
  api.postAs<AdminRallyingPoint>("/rallying_point", { body });

export const updateRallyingPoint = (id: string, body: RallyingPointInput) =>
  api.putAs<AdminRallyingPoint>(`/rallying_point/${id}`, { body });
