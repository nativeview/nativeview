import { Android, HybridObject, iOS } from 'nitro-core';

@iOS({ language: 'c++', implementation: { className: 'HybridNvRuntimeKit', include: '"HybridNvRuntime.hpp"' } })
@Android({ language: 'c++', implementation: { className: 'HybridNvRuntimeKit', include: '"HybridNvRuntime.hpp"' } })
export declare class NvRuntimeKit extends HybridObject {
  static getKitVersion(): string;
}

export * from '#nitro/NvRuntimeKit';
