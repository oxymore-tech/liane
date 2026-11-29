"use client";

import { Field, Label, Radio, RadioGroup } from "@headlessui/react";
import { type FormEvent, useId, useState } from "react";
import { Conflict } from "@/api/exception";
import { createTrip, createTripRequest } from "@/api/trips";
import type {
  Liane,
  Membership,
  TripDetail,
  TripDirection,
  TripRequest,
} from "@/api/types";
import { distanceLabel, sectionDistance } from "@/components/liane/labels";
import { PointName, PointRoute } from "@/components/rallying-point/point-name";
import { SelectField } from "@/components/select-field";
import {
  Button,
  FieldError,
  fieldClass,
  labelClass,
  mutedClass,
  Notice,
  toggleClass,
} from "@/components/ui";
import { cn } from "@/components/utils";
import { refusalMessage, timeLabel } from "./labels";

const SEAT_CHOICES = [1, 2, 3, 4, 5, 6];
const DEFAULT_SEATS = 3;
const DEFAULT_TIME = "07:30";

/** `field` désigne le champ fautif ; sans lui, l'erreur concerne tout le formulaire. */
type FormError = { field?: "time" | "section"; message: string };

const pad = (value: number) => String(value).padStart(2, "0");

const localDate = (date: Date) =>
  `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;

const tomorrow = () => {
  const date = new Date();
  date.setDate(date.getDate() + 1);
  return localDate(date);
};

const stopOption = (stop: { id: string; city: string; label: string }) => ({
  value: stop.id,
  content: <PointName point={stop} />,
});

/** Le tronçon habituel du membre, pris dans le sens du trajet. */
const usualSection = (membership: Membership, direction: TripDirection) =>
  direction === "Outbound"
    ? { fromId: membership.board_stop_id, toId: membership.alight_stop_id }
    : { fromId: membership.alight_stop_id, toId: membership.board_stop_id };

const localTime = (date: Date) =>
  `${pad(date.getHours())}:${pad(date.getMinutes())}`;

/** Le tronçon habituel du conducteur, élargi pour couvrir celui de la demande à laquelle il répond. */
const sectionCovering = (
  liane: Liane,
  membership: Membership,
  request: TripRequest,
) => {
  const usual = usualSection(membership, request.direction);
  const stops =
    request.direction === "Outbound" ? liane.stops : [...liane.stops].reverse();
  const indexOf = (id: string) => stops.findIndex((stop) => stop.id === id);
  const first = Math.min(indexOf(usual.fromId), indexOf(request.from_stop.id));
  const last = Math.max(indexOf(usual.toId), indexOf(request.to_stop.id));
  return { fromId: stops[first].id, toId: stops[last].id };
};

const requestTimeAt = (request: TripRequest, stopId: string) => {
  const stopTime = request.stop_times.find((time) => time.stop_id === stopId);
  return stopTime ? new Date(stopTime.time).getTime() : null;
};

/** Quand partir de `fromId` pour passer à l'heure souhaitée à l'arrêt du demandeur. */
const departureAnswering = (request: TripRequest, fromId: string) =>
  new Date(requestTimeAt(request, fromId) ?? request.departure_time);

const WORDING = {
  offer: {
    time: "Heure de départ",
    from: "Je pars de",
    to: "Je vais jusqu'à",
    submit: "Proposer ce trajet",
    failure: "Le trajet n'a pas été enregistré. Vérifiez le jour et l'heure.",
  },
  request: {
    time: "Heure souhaitée",
    from: "Je monte à",
    to: "Je descends à",
    submit: "Demander ce trajet",
    failure: "La demande n'a pas été enregistrée. Vérifiez le jour et l'heure.",
  },
};

/**
 * Proposer un trajet (`offer`), au besoin en réponse à une demande, ou en demander un (`request`) :
 * mêmes questions, sans les places pour une demande.
 */
export function TripForm({
  liane,
  membership,
  purpose,
  onCancel,
}: {
  liane: Liane;
  membership: Membership;
  purpose:
    | {
        kind: "offer";
        request?: TripRequest;
        onDone: (trip: TripDetail) => void;
      }
    | { kind: "request"; onDone: () => void };
  onCancel: () => void;
}) {
  const answered = purpose.kind === "offer" ? purpose.request : undefined;
  const wording = WORDING[purpose.kind];
  const usualDirection: TripDirection =
    membership.direction === "Return" ? "Return" : "Outbound";
  const initialDirection = answered?.direction ?? usualDirection;
  const [direction, setDirection] = useState(initialDirection);
  const [section, setSection] = useState(
    answered
      ? sectionCovering(liane, membership, answered)
      : usualSection(membership, initialDirection),
  );
  const [date, setDate] = useState(() =>
    answered
      ? localDate(departureAnswering(answered, section.fromId))
      : tomorrow(),
  );
  const [time, setTime] = useState(() =>
    answered
      ? localTime(departureAnswering(answered, section.fromId))
      : ((initialDirection === "Return"
          ? membership.return_time
          : membership.outbound_time
        )?.slice(0, 5) ?? DEFAULT_TIME),
  );
  const [isTimeEdited, setIsTimeEdited] = useState(false);
  const [seats, setSeats] = useState(DEFAULT_SEATS);
  const [error, setError] = useState<FormError | null>(null);
  const [sending, setSending] = useState(false);
  const errorId = useId();
  const timeError = error?.field === "time" ? error.message : null;

  const stops =
    direction === "Outbound" ? liane.stops : [...liane.stops].reverse();
  const indexOf = (id: string) => stops.findIndex((stop) => stop.id === id);
  const distance = sectionDistance(liane, section.fromId, section.toId);

  const first = liane.stops[0];
  const last = liane.stops[liane.stops.length - 1];

  const changeFrom = (fromId: string) => {
    setSection({ ...section, fromId });
    if (!answered || isTimeEdited || direction !== answered.direction) {
      return;
    }
    const departure = departureAnswering(answered, fromId);
    setDate(localDate(departure));
    setTime(localTime(departure));
  };

  const passingAtRequest = () => {
    if (!answered || direction !== answered.direction) {
      return null;
    }
    const left = requestTimeAt(answered, section.fromId);
    const wished = requestTimeAt(answered, answered.from_stop.id);
    const departure = new Date(`${date}T${time}`).getTime();
    if (left === null || wished === null || Number.isNaN(departure)) {
      return null;
    }
    return new Date(departure + wished - left).toISOString();
  };
  const passing = passingAtRequest();

  const changeDirection = (next: TripDirection) => {
    setDirection(next);
    setSection(usualSection(membership, next));
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const departure = new Date(`${date}T${time}`);
    if (Number.isNaN(departure.getTime())) {
      setError({
        field: "time",
        message: "Indiquez le jour et l'heure.",
      });
      return;
    }
    if (departure.getTime() < Date.now()) {
      setError({ field: "time", message: "Cette heure est déjà passée." });
      return;
    }
    if (indexOf(section.fromId) >= indexOf(section.toId)) {
      setError({
        field: "section",
        message:
          "L'arrivée doit se trouver après le départ, dans le sens choisi.",
      });
      return;
    }
    setSending(true);
    setError(null);
    const asked = {
      departure_time: departure.toISOString(),
      direction,
      from_stop_id: section.fromId,
      to_stop_id: section.toId,
    };
    try {
      if (purpose.kind === "request") {
        await createTripRequest(liane.id, asked);
        purpose.onDone();
        return;
      }
      const trip = await createTrip(liane.id, {
        ...asked,
        seat_count: seats,
        trip_request_id: purpose.request?.id,
      });
      purpose.onDone(trip);
    } catch (err) {
      setError({
        message:
          err instanceof Conflict ? refusalMessage(err) : wording.failure,
      });
      setSending(false);
    }
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      <Field>
        <Label className={labelClass}>Dans quel sens ?</Label>
        <RadioGroup
          value={direction}
          onChange={changeDirection}
          className="mt-1 grid grid-cols-1 gap-2"
        >
          {(["Outbound", "Return"] as const).map((choice) => (
            <Radio
              key={choice}
              value={choice}
              className={cn(
                toggleClass(direction === choice),
                "flex items-center px-3 py-2 text-left text-base",
              )}
            >
              <span>
                {choice === "Outbound" ? (
                  <PointRoute from={first} to={last} />
                ) : (
                  <PointRoute from={last} to={first} />
                )}
              </span>
            </Radio>
          ))}
        </RadioGroup>
      </Field>

      <div className="grid grid-cols-2 gap-3">
        <label className={labelClass}>
          Jour
          <input
            type="date"
            className={fieldClass}
            required
            min={localDate(new Date())}
            value={date}
            onChange={(event) => {
              setDate(event.target.value);
              setIsTimeEdited(true);
            }}
            aria-invalid={timeError ? true : undefined}
            aria-describedby={timeError ? errorId : undefined}
          />
        </label>
        <label className={labelClass}>
          {wording.time}
          <input
            type="time"
            className={fieldClass}
            required
            value={time}
            onChange={(event) => {
              setTime(event.target.value);
              setIsTimeEdited(true);
            }}
            aria-invalid={timeError ? true : undefined}
            aria-describedby={timeError ? errorId : undefined}
          />
        </label>
        {timeError && (
          <div className="col-span-2 -mt-2">
            <FieldError id={errorId}>{timeError}</FieldError>
          </div>
        )}
        {answered && passing && (
          <p className={`${mutedClass} col-span-2 -mt-2`}>
            Passage vers {timeLabel(passing)} à{" "}
            <PointName inline point={answered.from_stop} />, où monte{" "}
            {answered.user.pseudo ?? "le demandeur"}
            {timeLabel(passing) !== timeLabel(answered.departure_time) &&
              ` (heure souhaitée : ${timeLabel(answered.departure_time)})`}
            .
          </p>
        )}
      </div>

      <SelectField
        label={wording.from}
        value={section.fromId}
        options={stops.slice(0, -1).map(stopOption)}
        onChange={changeFrom}
      />

      <SelectField
        label={wording.to}
        value={section.toId}
        options={stops.slice(1).map(stopOption)}
        onChange={(toId) => setSection({ ...section, toId })}
        error={error?.field === "section" ? error.message : null}
      />

      {distance !== null && distance > 0 && (
        <p className={`${mutedClass} -mt-2`}>
          {liane.route_source === "Osrm"
            ? `${distanceLabel(distance)} par la route.`
            : `Environ ${distanceLabel(distance)} à vol d'oiseau.`}
        </p>
      )}

      {purpose.kind === "offer" && (
        <Field>
          <Label className={labelClass}>Places pour des passagers</Label>
          <RadioGroup
            value={seats}
            onChange={setSeats}
            className="mt-1 grid grid-cols-6 gap-1"
          >
            {SEAT_CHOICES.map((count) => (
              <Radio
                key={count}
                value={count}
                className={cn(
                  toggleClass(seats === count),
                  "flex items-center justify-center text-base",
                )}
              >
                {count}
              </Radio>
            ))}
          </RadioGroup>
        </Field>
      )}

      {error && !error.field && <Notice>{error.message}</Notice>}

      <div className="flex gap-3">
        <Button type="submit" loading={sending} className="flex-1">
          {wording.submit}
        </Button>
        <Button variant="secondary" onClick={onCancel}>
          Annuler
        </Button>
      </div>
    </form>
  );
}
