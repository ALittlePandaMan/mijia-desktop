import type {CameraFeatures,CameraMediaEvidence,CameraSessionControls} from './camera-types';

const unavailable:CameraSessionControls={talk:false,ptz:false};

// Model capabilities can arrive before authentication, or from a monitor
// catalog. Only the current authenticated native session grants control.
export function sessionControls(evidence?:CameraMediaEvidence):CameraSessionControls{
 // TUTK videoOnly can mean ten seconds without incoming audio. It says
 // nothing about the separate uplink. Cloud playlists have no uplink.
 if(!evidence?.controls||evidence.route==='cloud')return unavailable;
 if(evidence.protocolId!==4&&!(evidence.protocolId===1&&evidence.tutkVersion===25))return unavailable;
 return evidence.controls;
}

export function canMoveLens(features:CameraFeatures|undefined,primary:number,controls:CameraSessionControls):boolean{
 if(!controls.ptz||!features?.ptz||primary!==0)return false;
 return !features.lenses?.length||features.lenses.some(lens=>lens.id===primary&&lens.ptz);
}
