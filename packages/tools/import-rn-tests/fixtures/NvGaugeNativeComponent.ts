// Edge cases: no ViewProps (leaf), required props, string/int enums with a `self` variant,
// keyword (`type`) and reserved (`with`, `children`) prop names, negative defaults, nullable
// color, arrays, objects, payload-less and payload events.
import type { ColorValue } from 'react-native';
import type {
  BubblingEventHandler,
  DirectEventHandler,
  Double,
  Float,
  Int32,
  WithDefault,
} from 'react-native/Libraries/Types/CodegenTypes';
import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';

type ProgressPayload = Readonly<{
  loaded: Double;
  total?: Int32;
  phase: string;
}>;

export interface NativeProps {
  /** Current gauge value (required). */
  value: Float;
  label: string;
  type?: WithDefault<'arc' | 'ring' | 'self', 'ring'>;
  with?: Int32;
  children?: string;
  mode?: WithDefault<0 | 1 | -1, -1>;
  bias?: WithDefault<Float, -0.5>;
  tint?: ColorValue | null;
  tags?: ReadonlyArray<string>;
  insets?: Readonly<{ top: Float; left?: Float }>;
  points?: ReadonlyArray<{ label: string; score: Float }>;
  onLoad?: DirectEventHandler<null>;
  onProgress?: BubblingEventHandler<ProgressPayload>;
}

export default codegenNativeComponent<NativeProps>('NvGauge');
