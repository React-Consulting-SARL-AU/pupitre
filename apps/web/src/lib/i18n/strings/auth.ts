export const auth = {
  en: {
    "auth.signIn.title": "Sign in or sign up",
    "auth.signIn.description":
      "No account yet? It is created at your first sign-in.",
    "auth.signIn.email": "Email address",
    "auth.signIn.emailPlaceholder": "you@example.com",
    "auth.signIn.magicLink": "Send me a sign-in link",
    "auth.signIn.magicLinkPending": "Sending the link…",
    "auth.signIn.magicLinkFailed":
      "The link could not be sent. Check the address and try again.",
    "auth.signIn.sent": "A sign-in link is on its way to {email}.",
    "auth.signIn.sentFix":
      "The link is good for fifteen minutes. If nothing arrives, look in the spam folder.",
    "auth.signIn.passkey": "Use a passkey",
    "auth.signIn.passkeyPending": "Waiting for your device…",
    "auth.signIn.passkeyFailed":
      "No passkey answered. Use the sign-in link instead.",
    "auth.signIn.google": "Continue with Google",
    "auth.signIn.github": "Continue with GitHub",
    "auth.signIn.dataNotice":
      "Pupitre is hosted by Cloudflare in the United States.",
    "auth.signIn.dataNoticeLink": "Privacy",

    "auth.consent.title": "Where your data is kept",
    "auth.consent.description":
      "Pupitre asks your agreement before storing anything beyond your sign-in.",
    "auth.consent.whatLabel": "What is stored",
    "auth.consent.what":
      "Your account (email address, name), your organisations and their members, your servers' metadata and heartbeats, the audit log, and the mail you exchange with the platform.",
    "auth.consent.whereLabel": "Where",
    "auth.consent.where":
      "At Cloudflare, Inc., a United States company: the database and the files sit in eastern North America. This is a transfer outside Morocco and outside the European Union.",
    "auth.consent.whyLabel": "Why",
    "auth.consent.why":
      "Only to run the service: sign you in, show your servers and send the platform's mail.",
    "auth.consent.othersLabel": "Other recipients",
    "auth.consent.others":
      "GitHub or Google receive data only if you sign in with them. Stripe receives nothing today. Audience is measured with Cloudflare Web Analytics, without a cookie.",
    "auth.consent.withdrawLabel": "Withdrawing",
    "auth.consent.withdraw":
      "You withdraw this agreement by deleting your account:",
    "auth.consent.withdrawLink": "account settings",
    "auth.consent.privacyLink": "Read the privacy policy",
    "auth.consent.agree":
      "I agree to my data being stored and processed by Cloudflare in the United States, as described above.",
    "auth.consent.accept": "Agree and continue",
    "auth.consent.failed": "The agreement could not be recorded.",
    "auth.consent.decline": "Refuse and delete my account",
    "auth.consent.declineTitle": "Delete this account?",
    "auth.consent.declineLead":
      "Without your agreement, Pupitre keeps nothing: the account, its sessions and its personal organisation are erased now. You can sign up again later.",
    "auth.consent.declineConfirm": "Delete my account",
    "auth.consent.declinePending": "Deleting…",
    "auth.consent.declineFailed": "The account could not be deleted.",

    "auth.failure.link": "This sign-in link no longer works.",
    "auth.failure.linkFix":
      "A link lasts fifteen minutes and opens once. Ask for a new one below.",
    "auth.failure.cancelled": "The sign-in was cancelled.",
    "auth.failure.cancelledFix": "Start again, or choose another way below.",
    "auth.failure.interrupted": "The sign-in was interrupted.",
    "auth.failure.interruptedFix":
      "It took too long, or finished in another browser. Start again below.",
    "auth.failure.notLinked": "This email address already has an account.",
    "auth.failure.notLinkedFix":
      "Sign in the way you usually do, for example with a sign-in link.",
    "auth.failure.noEmail": "Your provider did not share an email address.",
    "auth.failure.noEmailFix":
      "Allow access to your email address there, or use a sign-in link.",
    "auth.failure.closed": "This account is closed.",
    "auth.failure.closedFix": "Write to {support} to have it reopened.",
    "auth.failure.unknown": "The sign-in did not go through.",
    "auth.failure.unknownFix":
      "Try again. If it keeps failing, write to {support}.",

    "auth.device.title": "Confirm a device",
    "auth.device.description": "Enter the code the app shows, then confirm.",
    "auth.device.codeLabel": "Code shown by the device",
    "auth.device.check": "Check the code",
    "auth.device.confirmLead":
      "A device is asking to open a session on your account. Check that this code is the one shown on the device.",
    "auth.device.foreignCode":
      "Confirm only a code your own app is showing right now.",
    "auth.device.foreignCodeFix":
      "Confirming a code someone sent you gives them your account.",
    "auth.device.requester": "Requested by",
    "auth.device.requesterApp": "The Pupitre app",
    "auth.device.grants": "It will get",
    "auth.device.grantsAccount": "Full access to your account",
    "auth.device.confirm": "Confirm this device",
    "auth.device.deny": "Refuse",
    "auth.device.approved": "Device confirmed.",
    "auth.device.approvedFix":
      "The Pupitre app takes over in a few seconds; open it if the browser did not.",
    "auth.device.openApp": "Open the Pupitre app",
    "auth.device.denied": "Request refused.",
    "auth.device.deniedFix": "If that was not you, no session was opened.",
    "auth.device.signInAgain":
      "Confirming a device needs a sign-in less than {minutes} minutes old.",
    "auth.device.signInAgainAction": "Sign in again",

    "auth.twoFactor.title": "Second factor",
    "auth.twoFactor.description":
      "Enter the code from your authentication app.",
    "auth.twoFactor.codeLabel": "Code from the app",
    "auth.twoFactor.recoveryLabel": "Recovery code",
    "auth.twoFactor.pending": "Checking…",
    "auth.twoFactor.wrongCode": "That code does not match.",
    "auth.twoFactor.wrongRecovery":
      "That recovery code is not valid, or it has already been used.",
    "auth.twoFactor.useRecovery": "Use a recovery code",
    "auth.twoFactor.useApp": "Back to the app code",
    "auth.twoFactor.recoveryFix":
      "Each code works once. Try the next one on your list.",
    "auth.twoFactor.codeFix":
      "The codes change every thirty seconds; check the phone's clock too.",

    "auth.invitation.title": "Invitation",
    "auth.invitation.description": "Join this organisation to see its servers.",
    "auth.invitation.accept": "Accept the invitation",
    "auth.invitation.accepting": "Accepting…",
    "auth.invitation.failed":
      "This invitation could not be accepted. It may have expired.",
    "auth.invitation.failedFix":
      "Ask the organisation's administrator for a new invitation.",
    "auth.invitation.wrongEmail":
      "This invitation was sent to another address than the one you are signed in with.",
    "auth.invitation.wrongEmailFix":
      "Sign out, then open the link with the account that received the email, or ask for an invitation to this address.",
  },
  fr: {
    "auth.signIn.title": "Connexion ou inscription",
    "auth.signIn.description":
      "Pas encore de compte ? Il se crée à votre première connexion.",
    "auth.signIn.email": "Adresse email",
    "auth.signIn.emailPlaceholder": "you@example.com",
    "auth.signIn.magicLink": "Recevoir un lien de connexion",
    "auth.signIn.magicLinkPending": "Envoi du lien…",
    "auth.signIn.magicLinkFailed":
      "Le lien n'a pas pu être envoyé. Vérifiez l'adresse et réessayez.",
    "auth.signIn.sent": "Un lien de connexion part vers {email}.",
    "auth.signIn.sentFix":
      "Le lien vaut quinze minutes. Sans rien dans la boîte, regardez les indésirables.",
    "auth.signIn.passkey": "Utiliser une clé d'accès",
    "auth.signIn.passkeyPending": "En attente de votre appareil…",
    "auth.signIn.passkeyFailed":
      "Aucune clé d'accès n'a répondu. Utilisez le lien de connexion.",
    "auth.signIn.google": "Continuer avec Google",
    "auth.signIn.github": "Continuer avec GitHub",
    "auth.signIn.dataNotice":
      "Pupitre est hébergé par Cloudflare aux États-Unis.",
    "auth.signIn.dataNoticeLink": "Confidentialité",

    "auth.consent.title": "Où sont gardées vos données",
    "auth.consent.description":
      "Pupitre demande votre accord avant de stocker quoi que ce soit au-delà de votre connexion.",
    "auth.consent.whatLabel": "Ce qui est stocké",
    "auth.consent.what":
      "Votre compte (adresse email, nom), vos organisations et leurs membres, les métadonnées et les battements de vos serveurs, le journal d’audit, et les emails échangés avec la plateforme.",
    "auth.consent.whereLabel": "Où",
    "auth.consent.where":
      "Chez Cloudflare, Inc., une société américaine : la base de données et les fichiers sont dans l’est de l’Amérique du Nord. C’est un transfert hors du Maroc et hors de l’Union européenne.",
    "auth.consent.whyLabel": "Pourquoi",
    "auth.consent.why":
      "Uniquement pour faire fonctionner le service : vous connecter, afficher vos serveurs et envoyer les emails de la plateforme.",
    "auth.consent.othersLabel": "Autres destinataires",
    "auth.consent.others":
      "GitHub ou Google ne reçoivent des données que si vous vous connectez avec eux. Stripe ne reçoit rien aujourd’hui. L’audience est mesurée par Cloudflare Web Analytics, sans cookie.",
    "auth.consent.withdrawLabel": "Retirer son accord",
    "auth.consent.withdraw":
      "Vous retirez cet accord en supprimant votre compte :",
    "auth.consent.withdrawLink": "réglages du compte",
    "auth.consent.privacyLink": "Lire la politique de confidentialité",
    "auth.consent.agree":
      "J’accepte que mes données soient stockées et traitées par Cloudflare aux États-Unis, comme décrit ci-dessus.",
    "auth.consent.accept": "Accepter et continuer",
    "auth.consent.failed": "L’accord n’a pas pu être enregistré.",
    "auth.consent.decline": "Refuser et supprimer mon compte",
    "auth.consent.declineTitle": "Supprimer ce compte ?",
    "auth.consent.declineLead":
      "Sans votre accord, Pupitre ne garde rien : le compte, ses sessions et son organisation personnelle sont effacés maintenant. Vous pourrez vous réinscrire plus tard.",
    "auth.consent.declineConfirm": "Supprimer mon compte",
    "auth.consent.declinePending": "Suppression…",
    "auth.consent.declineFailed": "Le compte n’a pas pu être supprimé.",

    "auth.failure.link": "Ce lien de connexion ne fonctionne plus.",
    "auth.failure.linkFix":
      "Un lien dure quinze minutes et ne s'ouvre qu'une fois. Demandez-en un nouveau ci-dessous.",
    "auth.failure.cancelled": "La connexion a été annulée.",
    "auth.failure.cancelledFix":
      "Recommencez, ou choisissez un autre moyen ci-dessous.",
    "auth.failure.interrupted": "La connexion a été interrompue.",
    "auth.failure.interruptedFix":
      "Elle a pris trop de temps, ou s'est terminée dans un autre navigateur. Recommencez ci-dessous.",
    "auth.failure.notLinked": "Cette adresse email a déjà un compte.",
    "auth.failure.notLinkedFix":
      "Connectez-vous comme d'habitude, par exemple avec un lien de connexion.",
    "auth.failure.noEmail":
      "Votre fournisseur n'a pas communiqué d'adresse email.",
    "auth.failure.noEmailFix":
      "Autorisez-y l'accès à votre adresse, ou utilisez un lien de connexion.",
    "auth.failure.closed": "Ce compte est fermé.",
    "auth.failure.closedFix": "Écrivez à {support} pour le faire rouvrir.",
    "auth.failure.unknown": "La connexion n'a pas abouti.",
    "auth.failure.unknownFix":
      "Réessayez. Si cela persiste, écrivez à {support}.",

    "auth.device.title": "Confirmer un appareil",
    "auth.device.description":
      "Entrez le code que l'app affiche, puis confirmez.",
    "auth.device.codeLabel": "Code affiché par l'appareil",
    "auth.device.check": "Vérifier le code",
    "auth.device.confirmLead":
      "Un appareil demande à ouvrir une session sur votre compte. Vérifiez que ce code est bien celui affiché sur l'appareil.",
    "auth.device.foreignCode":
      "Ne confirmez qu'un code que votre propre app affiche à l'instant.",
    "auth.device.foreignCodeFix":
      "Confirmer un code qu'on vous a envoyé donne votre compte à son auteur.",
    "auth.device.requester": "Demandé par",
    "auth.device.requesterApp": "L'app Pupitre",
    "auth.device.grants": "Elle obtiendra",
    "auth.device.grantsAccount": "Un accès complet à votre compte",
    "auth.device.confirm": "Confirmer cet appareil",
    "auth.device.deny": "Refuser",
    "auth.device.approved": "Appareil confirmé.",
    "auth.device.approvedFix":
      "L'app Pupitre prend la main dans quelques secondes ; ouvrez-la si le navigateur ne l'a pas fait.",
    "auth.device.openApp": "Ouvrir l'app Pupitre",
    "auth.device.denied": "Demande refusée.",
    "auth.device.deniedFix":
      "Si ce n'était pas vous, aucune session n'a été ouverte.",
    "auth.device.signInAgain":
      "Confirmer un appareil demande une connexion de moins de {minutes} minutes.",
    "auth.device.signInAgainAction": "Se reconnecter",

    "auth.twoFactor.title": "Second facteur",
    "auth.twoFactor.description":
      "Entrez le code de votre application d'authentification.",
    "auth.twoFactor.codeLabel": "Code de l'application",
    "auth.twoFactor.recoveryLabel": "Code de récupération",
    "auth.twoFactor.pending": "Vérification…",
    "auth.twoFactor.wrongCode": "Ce code ne correspond pas.",
    "auth.twoFactor.wrongRecovery":
      "Ce code de récupération n'est pas valable, ou il a déjà servi.",
    "auth.twoFactor.useRecovery": "Utiliser un code de récupération",
    "auth.twoFactor.useApp": "Revenir au code de l'application",
    "auth.twoFactor.recoveryFix":
      "Chaque code ne sert qu'une fois. Essayez le suivant sur votre liste.",
    "auth.twoFactor.codeFix":
      "Les codes changent toutes les trente secondes ; vérifiez aussi l'heure du téléphone.",

    "auth.invitation.title": "Invitation",
    "auth.invitation.description":
      "Rejoignez cette organisation pour voir ses serveurs.",
    "auth.invitation.accept": "Accepter l'invitation",
    "auth.invitation.accepting": "Acceptation…",
    "auth.invitation.failed":
      "Cette invitation n'a pas pu être acceptée. Elle a peut-être expiré.",
    "auth.invitation.failedFix":
      "Demandez une nouvelle invitation à l'administrateur de l'organisation.",
    "auth.invitation.wrongEmail":
      "Cette invitation a été envoyée à une autre adresse que celle de votre session.",
    "auth.invitation.wrongEmailFix":
      "Déconnectez-vous, puis ouvrez le lien avec le compte qui a reçu l'email, ou demandez une invitation pour cette adresse.",
  },
}
