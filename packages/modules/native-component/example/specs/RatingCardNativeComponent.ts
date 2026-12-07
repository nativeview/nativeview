// Standard React Native Fabric component spec imported by `nv codegen import-rn`.
// Compiled into typed `view!` bindings at build time via `nativeview_codegen::import_rn_file`.
import type { ColorValue, ViewProps } from 'react-native';
import type {
  DirectEventHandler,
  Double,
  Int32,
  WithDefault,
} from 'react-native/Libraries/Types/CodegenTypes';
import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';

type RateEvent = Readonly<{
  rating: Int32;
  previousRating: Int32;
  source: string;
}>;

export interface NativeProps extends ViewProps {
  /** Heading rendered by the host RatingCard view. */
  title: string;
  /** Current rating value from 0 to `maxRating`. */
  rating?: WithDefault<Int32, 3>;
  /** Maximum rating steps rendered by the host view. */
  maxRating?: WithDefault<Int32, 5>;
  /** Whether direct interaction is enabled on the host view. */
  interactive?: WithDefault<boolean, true>;
  /** Visual density preset. */
  variant?: WithDefault<'compact' | 'detailed', 'detailed'>;
  /** Optional accent color for filled rating indicators. */
  accentColor?: ColorValue;
  /** Fill opacity multiplier in `[0.0, 1.0]`. */
  highlightOpacity?: WithDefault<Double, 1.0>;
  /** Fired when the host view commits a new rating value. */
  onRate?: DirectEventHandler<RateEvent>;
  /** Fired when the host view resets the rating back to zero. */
  onReset?: DirectEventHandler<null>;
}

export default codegenNativeComponent<NativeProps>('RatingCard');
