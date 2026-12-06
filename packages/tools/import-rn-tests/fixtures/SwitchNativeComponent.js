/**
 * React Native's Switch Fabric spec (Flow): spreads ViewProps, so the component accepts children.
 * @flow strict-local
 */
import type {ViewProps} from '../../../../../Libraries/Components/View/ViewPropTypes';
import type {ColorValue} from '../../../../../Libraries/StyleSheet/StyleSheet';
import type {BubblingEventHandler, Int32, WithDefault} from '../../../../../Libraries/Types/CodegenTypes';
import codegenNativeCommands from '../../../../../Libraries/Utilities/codegenNativeCommands';
import codegenNativeComponent from '../../../../../Libraries/Utilities/codegenNativeComponent';

type NativeSwitchChangeEvent = Readonly<{
  value: boolean,
  target: Int32,
}>;

type SwitchNativeProps = Readonly<{
  ...ViewProps,
  disabled?: WithDefault<boolean, false>,
  value?: WithDefault<boolean, false>,
  tintColor?: ?ColorValue,
  onTintColor?: ?ColorValue,
  thumbTintColor?: ?ColorValue,
  onChange?: ?BubblingEventHandler<NativeSwitchChangeEvent>,
}>;

interface NativeCommands {
  readonly setValue: (viewRef: React.ElementRef<ComponentType>, value: boolean) => void;
}

export const Commands: NativeCommands = codegenNativeCommands<NativeCommands>({
  supportedCommands: ['setValue'],
});

export default codegenNativeComponent<SwitchNativeProps>('Switch', {
  paperComponentName: 'RCTSwitch',
  excludedPlatforms: ['android'],
  interfaceOnly: true,
}) as ComponentType;
