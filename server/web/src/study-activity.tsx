// SPDX-License-Identifier: MIT
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import type { DayActivity } from "./study-types";
import { activityLevels } from "./study-levels";
import { total } from "./study-ui";
export function StudyActivity({ days, serverNow }: { days: DayActivity[]; serverNow: number }) {
  const [selected, select] = useState<number | null>(null);
  const callout = useRef<HTMLDivElement>(null);
  // Fixed to the window, so it never adds to the page's height: under the day,
  // or over it when the window ends too soon, and always inside the window.
  useLayoutEffect(() => {
    function place() {
      const box = callout.current, cell = document.getElementById(`st-day-${selected}`); if (!box || !cell) return;
      const day = cell.getBoundingClientRect(), gap = 8, { clientWidth, clientHeight } = document.documentElement;
      const inside = (value: number, size: number, room: number) => Math.max(gap, Math.min(value, room - size - gap));
      const under = day.bottom + gap, over = day.top - gap - box.offsetHeight;
      const top = under + box.offsetHeight + gap <= clientHeight || over < gap ? under : over;
      box.style.left = `${inside(day.left + day.width / 2 - box.offsetWidth / 2, box.offsetWidth, clientWidth)}px`;
      box.style.top = `${inside(top, box.offsetHeight, clientHeight)}px`;
      // A tapped or focused day can scroll away; its details go with it.
      box.style.visibility = day.bottom <= 0 || day.top >= clientHeight ? "hidden" : "visible";
    }
    place();
    window.addEventListener("scroll", place, true); window.addEventListener("resize", place);
    return () => { window.removeEventListener("scroll", place, true); window.removeEventListener("resize", place); };
  }, [selected, days, serverNow]);
  const cells = useMemo(() => {
    const today = new Date(serverNow), weekday = (today.getDay() + 6) % 7;
    return Array.from({ length: 182 }, (_, index) => {
      const day = index - 175 - weekday;
      return { day, counts: days.find(item => item.day === day) ?? { day, new: 0, learning: 0, review: 0 } };
    });
  }, [days, serverNow]);
  const levelOf = useMemo(() => activityLevels(cells.map(cell => total(cell.counts))), [cells]);
  const reviews = cells.reduce((sum, cell) => sum + total(cell.counts), 0);
  if (!reviews) return null;
  const chosen = cells.find(cell => cell.day === selected), count = chosen ? total(chosen.counts) : 0;
  function date(day: number) { const result = new Date(serverNow); result.setDate(result.getDate() + day); return result.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" }); }
  function key(event: KeyboardEvent) {
    if (event.key === "Escape") { select(null); event.preventDefault(); return; }
    const step: Record<string, number> = { ArrowLeft: -7, ArrowRight: 7, ArrowUp: -1, ArrowDown: 1 };
    if (step[event.key] !== undefined) { select(Math.max(cells[0]!.day, Math.min(0, (selected ?? 0) + step[event.key]!))); event.preventDefault(); }
  }
  return <section className="st-card st-activity st-stack" aria-label="Activity"><h2>Activity</h2>
    <div className="st-heat" role="grid" aria-label="Reviews in the last 26 weeks. Use arrow keys for daily details." tabIndex={0} onKeyDown={key} onMouseLeave={() => select(null)} onBlur={() => select(null)} aria-activedescendant={chosen ? `st-day-${chosen.day}` : undefined}>
      {cells.map(({ day, counts }) => { const n = total(counts), level = levelOf(n);
        return day > 0 ? <span key={day} className="future" aria-hidden="true" onMouseEnter={() => select(null)} /> : <span role="gridcell" id={`st-day-${day}`} key={day} aria-label={`${date(day)}, ${n} ${n === 1 ? "review" : "reviews"}`} aria-selected={selected === day} className={`l${level} ${day === 0 ? "now" : ""}`}
          onMouseEnter={() => select(day)} onPointerDown={event => { if (event.pointerType !== "mouse") select(selected === day ? null : day); }} />;
      })}
    </div><p className="muted st-small">{reviews} {reviews === 1 ? "review" : "reviews"} in the last 26 weeks</p>
    {chosen && <div ref={callout} className="st-callout" role="status"><strong>{selected === 0 ? "Today so far" : date(selected!)}</strong><p>{count ? `${count} ${count === 1 ? "review" : "reviews"}` : "No reviews"}</p>
      {count > 0 && <div className="st-split3">{(["new", "learning", "review"] as const).map(kind => <i key={kind} className={`b-${kind}`} style={{ flex: chosen.counts[kind] }} />)}</div>}
      {(["new", "learning", "review"] as const).map(kind => <p key={kind}>{kind === "new" ? "New" : kind === "learning" ? "Learning" : "Review"}<span>{chosen.counts[kind]}</span></p>)}
    </div>}
  </section>;
}
