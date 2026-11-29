"use client";

import { useQuery } from "@tanstack/react-query";
import Link from "next/link";
import { listTripSummaries } from "@/api/trips";
import type { Liane, TripSummary } from "@/api/types";
import { PointRoute } from "@/components/rallying-point/point-name";
import {
  buttonClass,
  Card,
  Chevron,
  mutedClass,
  sectionTitleClass,
} from "@/components/ui";
import { joinForTripHref, seatsLabel, tripDateLabel } from "./labels";

function SummaryCard({ trip }: { trip: TripSummary }) {
  return (
    <Link href={`/trajet/${trip.id}`} className="group block rounded-card">
      <Card className="flex items-center gap-2 transition-colors group-hover:border-liane group-active:bg-pale">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <h3 className="font-bold">{tripDateLabel(trip.departure_time)}</h3>
          <p>
            <PointRoute from={trip.from_stop} to={trip.to_stop} />
          </p>
          <p className={mutedClass}>{seatsLabel(trip)}</p>
        </div>
        <Chevron className="-rotate-90" />
      </Card>
    </Link>
  );
}

/** Pour qui n'est pas membre : les trajets ouverts de la liane, sans personne de nommé. */
export function TripSummaries({
  liane,
  isLoggedIn,
}: {
  liane: Liane;
  isLoggedIn: boolean;
}) {
  const { data: trips } = useQuery({
    queryKey: ["trips", "summary", liane.id],
    queryFn: () => listTripSummaries(liane.id),
  });
  const next = trips?.find((trip) => trip.seats_left > 0);
  if (!trips || trips.length === 0) {
    return null;
  }

  return (
    <section className="flex flex-col gap-3">
      <h2 className={sectionTitleClass}>Prochains trajets</h2>
      {trips.map((trip) => (
        <SummaryCard key={trip.id} trip={trip} />
      ))}
      {next && (
        <Link
          href={joinForTripHref(next, isLoggedIn)}
          className={buttonClass("primary")}
        >
          Rejoindre et prendre une place
        </Link>
      )}
    </section>
  );
}
