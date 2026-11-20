/**
 * SLOT studio5-vivid-panel. The place of the adjustment panel of HDR Vivid in the HDR section of the Render Settings of the
 * Deliver page (`panels.tsx`, `HdrPanel`), beneath the settings of HDR Vivid, shown while HDR Vivid is on for a film that
 * carries it. The Deliver page writes none of that panel: it is a component of its own (`desktop/src/studio/deliver/vivid/`).
 *
 * To mount it: import the component here and give it as `VIVID_ADJUST`. It is given the settings of HDR Vivid of the form, the
 * timeline that is rendered, and whether the settings are off; and it changes the form by `onChange`, with what it changes
 * alone: the sets of a curve that it works out go into `sets` with `curve: "given"` (which the form then asks of the engine as
 * `hdr.vivid.sets`, checked field by field by the shell), and the gains of saturation into `saturation`. With no panel
 * mounted, the curve "Adjusted" is not offered.
 */
import type { ComponentType } from 'react';
import type { Timeline } from '../engine';
import type { DeliverForm } from './form';

export interface VividAdjustProps {
  value: DeliverForm['vivid'];
  timeline: Timeline | null;
  disabled: boolean;
  onChange: (change: Partial<DeliverForm['vivid']>) => void;
}

/** The adjustment panel of HDR Vivid; null until it is mounted. */
export const VIVID_ADJUST: ComponentType<VividAdjustProps> | null = null;
