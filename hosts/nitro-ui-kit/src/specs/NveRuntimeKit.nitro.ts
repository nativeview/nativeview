import { Android, HybridObject, iOS } from 'nitro-core';

@iOS({ language: 'c++', implementation: { className: 'HybridNveRuntimeKit', include: '"HybridNveRuntimeKit.hpp"' } })
@Android({ language: 'c++', implementation: { className: 'HybridNveRuntimeKit', include: '"HybridNveRuntimeKit.hpp"' } })
export declare class NveRuntimeKit extends HybridObject {
  static getKitVersion(): string;
}

export * from '#nitro/NveRuntimeKit';
