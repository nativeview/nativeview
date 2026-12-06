// A component named after a Rust keyword, with keyword props and a keyword payload field.
import type { DirectEventHandler, WithDefault } from 'react-native/Libraries/Types/CodegenTypes';
import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';

export interface NativeProps {
  loop?: WithDefault<boolean, true>;
  crate?: string;
  onMatch?: DirectEventHandler<Readonly<{ self: string }>>;
}

export default codegenNativeComponent<NativeProps>('type');
