import { Fragment, useEffect, useRef, useState } from "react";

import { cn } from "./cn";
import { composingKey } from "./rows";
import { NOTE_ID } from "./text";

const KINDS = {
  digits: { strip: /\D/g, pattern: "[0-9]", mode: "numeric", complete: "one-time-code" },
  letters: { strip: /[^A-Za-z0-9]/g, pattern: "[A-Za-z0-9]", mode: "text", complete: "off" },
} as const;

function Dash() {
  return <span aria-hidden className="h-0.5 w-2 shrink-0 rounded-full bg-ink-faint/60" />;
}

export function CodeCells({
  name,
  id,
  length,
  kind = "digits",
  half,
  label,
  autoFocus,
  invalid,
  send = true,
  given,
}: {
  name: string;
  id?: string;
  length: number;
  kind?: keyof typeof KINDS;
  half?: boolean;
  label: string;
  autoFocus?: boolean;
  invalid?: boolean;
  send?: boolean;
  given?: string | null;
}) {
  const { strip, pattern, mode, complete } = KINDS[kind];
  const clean = (text: string) => text.replace(strip, "").slice(0, length).toUpperCase();
  const [value, setValue] = useState(() => clean(given ?? ""));
  const [preedit, setPreedit] = useState<string | null>(null);
  const composing = preedit !== null;
  const [focused, setFocused] = useState(false);
  const field = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const form = field.current?.form;
    if (!form || !send || composing || value.length !== length) return;
    const timer = window.setTimeout(() => form.requestSubmit(), given ? 760 : 180);
    const cancel = () => window.clearTimeout(timer);
    form.addEventListener("submit", cancel);
    window.addEventListener("pagehide", cancel);
    return () => {
      cancel();
      form.removeEventListener("submit", cancel);
      window.removeEventListener("pagehide", cancel);
    };
  }, [send, value, length, given, composing]);

  const at = Math.min(value.length, length - 1);
  const middle = length / 2;
  const written =
    half && value.length > middle ? `${value.slice(0, middle)}-${value.slice(middle)}` : value;
  return (
    <div data-cursor-host className="relative px-4 py-4">
      <div aria-hidden className="flex items-center justify-center gap-1.5 sm:gap-2">
        {Array.from({ length }, (_, i) => {
          const letter = value[i];
          return (
            <Fragment key={i}>
              {half && i === middle && <Dash />}
              <span
                data-at={focused && i === at ? "" : undefined}
                className="cell well relative grid h-[52px] w-11 min-w-0 shrink place-items-center rounded-md font-mono text-[22px] font-semibold text-ink"
              >
                {letter && (
                  <span
                    key={letter + i}
                    className="pop"
                    style={given ? { animationDelay: `${i * 45}ms` } : undefined}
                  >
                    {letter}
                  </span>
                )}
                {focused && i === at && (
                  <span data-cursor-slot className="cell-slot absolute h-[27px] w-[13px]" />
                )}
              </span>
            </Fragment>
          );
        })}
      </div>
      <input
        ref={field}
        id={id}
        name={name}
        aria-label={label}
        aria-invalid={invalid || undefined}
        aria-describedby={invalid ? NOTE_ID : undefined}
        autoFocus={autoFocus}
        inputMode={mode}
        autoComplete={complete}
        autoCapitalize="characters"
        spellCheck={false}
        dir="ltr"
        required
        pattern={half ? `${pattern}{${middle}}-${pattern}{${middle}}` : `${pattern}{${length}}`}
        value={preedit ?? written}
        onCompositionStart={(event) => setPreedit(event.currentTarget.value)}
        onCompositionEnd={(event) => {
          setPreedit(null);
          setValue(clean(event.currentTarget.value));
        }}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        onKeyDown={(event) => {
          if (!send || composing || event.key !== "Enter" || composingKey(event)) return;
          event.preventDefault();
          if (value.length === length) event.currentTarget.form?.requestSubmit();
        }}
        onChange={(event) => {
          const input = event.nativeEvent;
          if (input instanceof InputEvent ? input.isComposing : composing)
            setPreedit(event.currentTarget.value);
          else setValue(clean(event.currentTarget.value));
        }}
        className="code-input absolute inset-0 size-full cursor-text opacity-0"
      />
    </div>
  );
}

export function CodeTiles({
  code,
  label,
  small,
}: {
  code: string;
  label: string;
  small?: boolean;
}) {
  const letters = code.split("");
  return (
    <span className={cn("inline-flex items-center", small ? "gap-[3px]" : "gap-[5px] sm:gap-1.5")}>
      <span className="sr-only">
        {label}: {letters.filter((one) => one !== "-").join(" ")}
      </span>
      {letters.map((letter, i) =>
        letter === "-" || letter === " " ? (
          // oxlint-disable-next-line react/no-array-index-key -- the place of a letter in a code is what it is
          <span key={i} aria-hidden className={cn("flex justify-center", small ? "w-2" : "w-3")}>
            <Dash />
          </span>
        ) : (
          <span
            // oxlint-disable-next-line react/no-array-index-key -- the place of a letter in a code is what it is
            key={i}
            aria-hidden
            style={{ animationDelay: `${i * 30}ms` }}
            className={cn(
              "sheet rise grid place-items-center bg-lifted font-mono font-semibold text-ink",
              small
                ? "h-7 w-[21px] rounded-xs text-[14px]"
                : "h-[46px] w-[34px] rounded-sm text-[22px] sm:w-9",
            )}
          >
            {letter}
          </span>
        ),
      )}
    </span>
  );
}
