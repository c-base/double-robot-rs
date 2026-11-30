# Prior art

Searched on 2026-11-30 for anything that talks to an original Double without Double's iOS SDK. I found nothing. Every public project either wraps the SDK on an iPad or went through Double's cloud service.

## Built on the iOS SDK

These need an iPad or iPhone running the SDK, so they don't help a Mac talk to the robot directly. They might still help as references for how people used the API.

- [NickJosephson/Double-Robot-Remote-Client](https://github.com/NickJosephson/Double-Robot-Remote-Client) is a Swift iOS app paired with a [desktop server](https://github.com/NickJosephson/Double-Robot-Remote-Server). The desktop drives the robot through the iPad, so it's the "iPad as bridge" setup, already written. Last touched around 2019.
- [laboratoriumDIBRIS/double-basic-controller](https://github.com/laboratoriumDIBRIS/double-basic-controller) is an Objective-C++ human-robot interaction app from 2018.
- [Navneethk/Cordova-Double-Robotics](https://github.com/Navneethk/Cordova-Double-Robotics) is a Cordova plugin around the SDK.
- A GitHub code search for `com.doublerobotics.pancho` mostly turns up the Info.plist of more apps like these, such as `hoodedapollo/SofAr_DoubleRobot` and `r0bertLiu/Oculomotor`.

## Other

- [robertoandrade/meshblu-double](https://github.com/robertoandrade/meshblu-double) is a Node.js controller, but it drove the robot through Double's web app at `beta.doublerobotics.com`, not a local link. That service is very likely gone.
- [mjlyons/robolab](https://github.com/mjlyons/robolab) is just a submodule pointing at the SDK.
- [fundthmcalculus/redouble](https://github.com/fundthmcalculus/redouble) is a Xamarin iOS app for a modified rotating head, not the base.
- [doublerobotics/d3-sdk](https://github.com/doublerobotics/d3-sdk) is the official SDK for the Double 3. That model runs its own Linux computer and doesn't use an iPad or this protocol.

## iAP host implementations

Before it turned out iAP wasn't needed, I looked for an open-source iAP host to run on the Mac. Nothing usable came up. The open projects implement the accessory side, for example [SparkFun's Apple accessory library](https://github.com/sparkfun/SparkFun_Apple_Accessory_Arduino_Library), which also ships as a precompiled blob. Since channel 1 speaks DRCom directly (see [transport.md](transport.md)), this doesn't matter any more.
