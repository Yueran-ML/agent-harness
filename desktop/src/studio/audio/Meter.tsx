import type { MeterChannel } from '../engine';
import { clamp } from './taper';
export const meterText = (value: number | null | undefined) =>
  value == null || !Number.isFinite(value) || value <= -200 ? '−∞ dBFS' : value.toFixed(1) + ' dBFS';
export function Meter({ values = [], channels = 1, label, disabled = false, shadow = false }: {
  values?: readonly MeterChannel[]; channels?: number; label: string; disabled?: boolean; shadow?: boolean;
}) {
  return <div className="audio-meter" data-disabled={disabled || undefined} data-shadow={shadow || undefined}>
    {Array.from({ length: channels }, (_, i) => {
      const value = disabled ? undefined : values[i];
      return <div key={i} className="audio-meter-well" data-over={(value?.peak ?? -Infinity) > 0 || undefined} role="meter" aria-label={`${label} ${i + 1}`} aria-valuemin={-60} aria-valuemax={0}
        aria-valuenow={clamp(value?.bar ?? -60, -60, 0)} aria-valuetext={meterText(value?.bar)}>
        <i className="audio-meter-bar" style={{ height: '100%', clipPath: `inset(${(1 - clamp(value?.bar_position ?? 0, 0, 1)) * 100}% 0 0)` }} />
        {value?.peak_position != null && <b className="audio-meter-peak" style={{ bottom: `${clamp(value.peak_position, 0, 1) * 100}%` }} />}
      </div>;
    })}
  </div>;
}
