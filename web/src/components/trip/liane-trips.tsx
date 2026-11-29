"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useRouter } from "next/navigation";
import { useState } from "react";
import {
  listLianeTrips,
  listTripRequests,
  withdrawTripRequest,
} from "@/api/trips";
import type { Liane, Membership, TripRequest } from "@/api/types";
import { PointRoute } from "@/components/rallying-point/point-name";
import { Button, Card, mutedClass, sectionTitleClass } from "@/components/ui";
import { tripDateLabel } from "./labels";
import { TripCard } from "./trip-card";
import { TripForm } from "./trip-form";

type OpenForm =
  | { kind: "offer"; request?: TripRequest }
  | { kind: "request" }
  | null;

function RequestCard({
  request,
  withActions,
  onAnswer,
  onWithdraw,
}: {
  request: TripRequest;
  /** Masquées pendant qu'un formulaire est ouvert, pour ne pas doubler son bouton. */
  withActions: boolean;
  onAnswer: () => void;
  onWithdraw: () => Promise<void>;
}) {
  const [withdrawing, setWithdrawing] = useState(false);
  const withdraw = async () => {
    setWithdrawing(true);
    await onWithdraw();
    setWithdrawing(false);
  };

  return (
    <Card className="flex flex-col gap-2">
      <h3 className="font-bold">{tripDateLabel(request.departure_time)}</h3>
      <p>
        <PointRoute from={request.from_stop} to={request.to_stop} />
      </p>
      <p className={mutedClass}>
        {request.is_mine
          ? "Votre demande : les conducteurs de la liane sont prévenus."
          : `Demandé par ${request.user.pseudo ?? "un membre"}`}
      </p>
      {withActions && request.is_mine && (
        <Button variant="secondary" loading={withdrawing} onClick={withdraw}>
          Retirer ma demande
        </Button>
      )}
      {withActions && !request.is_mine && (
        <Button variant="secondary" onClick={onAnswer}>
          Proposer ce trajet
        </Button>
      )}
    </Card>
  );
}

/** Pour un membre : les trajets à venir de la liane, les trajets demandés, de quoi proposer ou demander. */
export function LianeTrips({
  liane,
  membership,
}: {
  liane: Liane;
  membership: Membership;
}) {
  const router = useRouter();
  const queryClient = useQueryClient();
  const [form, setForm] = useState<OpenForm>(null);
  const { data: trips } = useQuery({
    queryKey: ["trips", "liane", liane.id],
    queryFn: () => listLianeTrips(liane.id),
  });
  const requestKey = ["trip-requests", liane.id];
  const { data: requests } = useQuery({
    queryKey: requestKey,
    queryFn: () => listTripRequests(liane.id),
  });
  const refreshRequests = () =>
    queryClient.invalidateQueries({ queryKey: requestKey });

  const withdraw = async (request: TripRequest) => {
    await withdrawTripRequest(request.id);
    await refreshRequests();
  };
  const closeAfterRequest = async () => {
    await refreshRequests();
    setForm(null);
  };

  return (
    <section className="flex flex-col gap-3">
      <h2 className={sectionTitleClass}>Prochains trajets</h2>
      {trips?.length === 0 && (
        <p className="px-1 text-gris">
          Aucun trajet prévu pour l'instant. Proposez le vôtre, ou dites quel
          trajet vous cherchez : les autres membres sont prévenus.
        </p>
      )}
      {trips?.map((trip) => (
        <TripCard key={trip.id} trip={trip} />
      ))}

      {requests && requests.length > 0 && (
        <>
          <h2 className={sectionTitleClass}>Trajets demandés</h2>
          {requests.map((request) => (
            <RequestCard
              key={request.id}
              request={request}
              withActions={!form && liane.is_active}
              onAnswer={() => setForm({ kind: "offer", request })}
              onWithdraw={() => withdraw(request)}
            />
          ))}
        </>
      )}

      {form?.kind === "offer" && (
        <Card>
          <h3 className="mb-3 text-lg font-bold">Proposer un trajet</h3>
          <TripForm
            key={form.request?.id ?? "offer"}
            liane={liane}
            membership={membership}
            purpose={{
              kind: "offer",
              request: form.request,
              onDone: (trip) => router.push(`/trajet/${trip.id}`),
            }}
            onCancel={() => setForm(null)}
          />
        </Card>
      )}
      {form?.kind === "request" && (
        <Card>
          <h3 className="mb-3 text-lg font-bold">Je cherche un trajet</h3>
          <TripForm
            liane={liane}
            membership={membership}
            purpose={{ kind: "request", onDone: closeAfterRequest }}
            onCancel={() => setForm(null)}
          />
        </Card>
      )}
      {!form && liane.is_active && (
        <>
          <Button onClick={() => setForm({ kind: "offer" })}>
            Proposer un trajet
          </Button>
          <Button
            variant="secondary"
            onClick={() => setForm({ kind: "request" })}
          >
            Je cherche un trajet
          </Button>
        </>
      )}
    </section>
  );
}
